// CUPTI injection shim for chronon.
//
// Loaded by the CUDA driver when CUDA_INJECTION64_PATH points at this
// library. The driver calls InitializeInjection() once, before the first
// CUDA call completes. We enable the CUPTI Activity API for kernels, memcpy,
// memset and the launch API calls, stamp every record with CLOCK_MONOTONIC
// so the profiler can merge them with its own samples, and append records
// to <CHRONON_GPU_TRACE>/<pid>.bin. Forked children that initialize CUDA
// get their own file.
//
// Every launch also posts a notice {tid, correlation id, timestamp} into a
// shared-memory ring at <CHRONON_GPU_TRACE>/<pid>.notice and wakes the
// profiler through a futex, so it can read the launching thread's stack
// right away. Notices are rate limited per thread.
//
// Record format (little endian, fixed size, see chronon-gpu/src/trace.rs):
//   header: "CHRGPU01" magic, u64 pid, u64 CLOCK_REALTIME ns, u64 CLOCK_MONOTONIC ns
//   then a stream of 56 byte records tagged by a u8 kind.

#define _GNU_SOURCE
#include <cupti.h>
#include <cupti_activity.h>
#include <cupti_callbacks.h>
#include <cupti_driver_cbid.h>
#include <cupti_runtime_cbid.h>
#include <dlfcn.h>
#include <fcntl.h>
#include <link.h>
#include <linux/futex.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

#define BUF_SIZE (8 * 1024 * 1024)
#define FLUSH_PERIOD_MS 100
#define NOTICE_INTERVAL_NS (100 * 1000)

enum RecordKind {
    REC_KERNEL = 1,
    REC_MEMCPY = 2,
    REC_MEMSET = 3,
    REC_API = 4,
    REC_STRING = 6,
    // copy_kind 0 = error, 1 = info; payload like REC_STRING.
    REC_STATUS = 8,
};

typedef struct __attribute__((packed)) {
    uint8_t kind;
    uint8_t copy_kind;
    uint16_t cbid;
    uint32_t device;
    uint32_t context;
    uint32_t stream;
    uint32_t correlation;
    uint32_t thread;      // host tid for api records
    uint64_t start;       // CLOCK_MONOTONIC ns
    uint64_t end;
    uint64_t bytes;       // memcpy/memset bytes; string length
    uint32_t name_id;     // kernel: string id
    uint32_t pad;
} Record;

_Static_assert(sizeof(Record) == 56, "record layout");

static FILE *g_out;
static pthread_mutex_t g_lock = PTHREAD_MUTEX_INITIALIZER;
static uint32_t g_next_string = 1;
static CUpti_SubscriberHandle g_subscriber;

// ---- launch notices (layout mirrored in chronon-gpu/src/notice.rs) ------
#define NOTICE_MAGIC 0x4348524e4f544331ull
#define NOTICE_CAPACITY 4096
typedef struct {
    _Atomic uint64_t magic;
    _Atomic uint32_t write;
    _Atomic uint32_t read;
    _Atomic uint32_t futex;
    uint32_t pad[11];
} NoticeHeader;
typedef struct {
    _Atomic uint32_t tid;
    _Atomic uint32_t correlation;
    _Atomic uint64_t launch_ts_ns;
} NoticeEntry;
_Static_assert(sizeof(NoticeHeader) == 64, "notice header");
_Static_assert(sizeof(NoticeEntry) == 16, "notice entry");

static NoticeHeader *g_notice;
static NoticeEntry *g_notice_entries;
static pthread_mutex_t g_notice_lock = PTHREAD_MUTEX_INITIALIZER;
static __thread uint64_t t_last_notice_ns;
static __thread uint32_t t_tid;

static uint64_t CUPTIAPI monotonic_ns(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (uint64_t)ts.tv_sec * 1000000000ull + (uint64_t)ts.tv_nsec;
}

static void write_status(int error, const char *message);

// CUPTI is resolved at runtime, so the shim links against nothing but libc
// and works with whichever libcupti the process can reach: one already
// loaded (torch wheels ship their own), the CUDA toolkit, or the pip
// nvidia package next to libcudart.
#define CUPTI_FUNCS(X)                                                        \
    X(cuptiActivityEnable)                                                    \
    X(cuptiActivityEnableDriverApi)                                           \
    X(cuptiActivityEnableRuntimeApi)                                          \
    X(cuptiActivityFlushAll)                                                  \
    X(cuptiActivityFlushPeriod)                                               \
    X(cuptiActivityGetNextRecord)                                             \
    X(cuptiActivityGetNumDroppedRecords)                                      \
    X(cuptiActivityRegisterCallbacks)                                         \
    X(cuptiActivityRegisterTimestampCallback)                                 \
    X(cuptiEnableCallback)                                                    \
    X(cuptiGetCallbackName)                                                   \
    X(cuptiGetResultString)                                                   \
    X(cuptiSetThreadIdType)                                                   \
    X(cuptiSubscribe)

#define DECLARE_PTR(name) static __typeof__(name) *p_##name;
CUPTI_FUNCS(DECLARE_PTR)
#undef DECLARE_PTR
#define cuptiActivityEnable p_cuptiActivityEnable
#define cuptiActivityEnableDriverApi p_cuptiActivityEnableDriverApi
#define cuptiActivityEnableRuntimeApi p_cuptiActivityEnableRuntimeApi
#define cuptiActivityFlushAll p_cuptiActivityFlushAll
#define cuptiActivityFlushPeriod p_cuptiActivityFlushPeriod
#define cuptiActivityGetNextRecord p_cuptiActivityGetNextRecord
#define cuptiActivityGetNumDroppedRecords p_cuptiActivityGetNumDroppedRecords
#define cuptiActivityRegisterCallbacks p_cuptiActivityRegisterCallbacks
#define cuptiActivityRegisterTimestampCallback p_cuptiActivityRegisterTimestampCallback
#define cuptiEnableCallback p_cuptiEnableCallback
#define cuptiGetCallbackName p_cuptiGetCallbackName
#define cuptiGetResultString p_cuptiGetResultString
#define cuptiSetThreadIdType p_cuptiSetThreadIdType
#define cuptiSubscribe p_cuptiSubscribe

static const char *g_cupti_soname = "libcupti.so.13";
static char g_cupti_path[4096];
static char g_cupti_searched[4096];

static void note_searched(const char *path) {
    size_t used = strlen(g_cupti_searched);
    size_t len = strlen(path);
    if (used + len + 2 >= sizeof g_cupti_searched) return;
    if (used) g_cupti_searched[used++] = ' ';
    memcpy(g_cupti_searched + used, path, len + 1);
}

static int find_cudart_dir(struct dl_phdr_info *info, size_t size, void *out) {
    (void)size;
    const char *name = info->dlpi_name;
    const char *base = name ? strrchr(name, '/') : NULL;
    if (!base || strncmp(base + 1, "libcudart", 9) != 0) return 0;
    size_t len = (size_t)(base - name);
    if (len >= 4000) return 0;
    memcpy(out, name, len);
    ((char *)out)[len] = 0;
    return 1;
}

static void *try_dir(const char *dir, const char *sub) {
    if (!dir || !*dir) return NULL;
    char path[4096];
    snprintf(path, sizeof path, "%s%s/%s", dir, sub, g_cupti_soname);
    note_searched(path);
    return dlopen(path, RTLD_NOW | RTLD_GLOBAL);
}

// Search order: already loaded in this process, CHRONON_CUPTI_LIB, next to
// the libcudart that is loaded (pip wheels), CUDA_HOME, the usual toolkit
// roots, then the default loader search (LD_LIBRARY_PATH, ldconfig).
static void *load_cupti(void) {
    void *h = dlopen(g_cupti_soname, RTLD_NOW | RTLD_NOLOAD);
    if (h) return h;
    const char *explicit_path = getenv("CHRONON_CUPTI_LIB");
    if (explicit_path && *explicit_path) {
        note_searched(explicit_path);
        if ((h = dlopen(explicit_path, RTLD_NOW | RTLD_GLOBAL))) return h;
    }
    char cudart_dir[4096] = "";
    if (dl_iterate_phdr(find_cudart_dir, cudart_dir) && (h = try_dir(cudart_dir, ""))) return h;
    const char *roots[] = {getenv("CUDA_HOME"), getenv("CUDA_PATH"), "/usr/local/cuda", "/opt/cuda", NULL};
    const char *subs[] = {"/lib64", "/targets/x86_64-linux/lib", "/extras/CUPTI/lib64", "/targets/sbsa-linux/lib"};
    for (int r = 0; r < 4; r++) {
        if (!roots[r]) continue;
        for (size_t i = 0; i < sizeof subs / sizeof subs[0]; i++)
            if ((h = try_dir(roots[r], subs[i]))) return h;
    }
    return dlopen(g_cupti_soname, RTLD_NOW | RTLD_GLOBAL);
}

static int resolve_cupti(void) {
    void *h = load_cupti();
    if (!h) {
        char msg[8192];
        snprintf(msg, sizeof msg, "%s not found in the target process; searched: %s", g_cupti_soname,
                 g_cupti_searched[0] ? g_cupti_searched : "(default loader path only)");
        write_status(1, msg);
        return 0;
    }
    Dl_info where;
    void *probe = dlsym(h, "cuptiSubscribe");
    if (probe && dladdr(probe, &where) && where.dli_fname)
        snprintf(g_cupti_path, sizeof g_cupti_path, "%s", where.dli_fname);
#define RESOLVE(name)                                                         \
    p_##name = (__typeof__(p_##name))dlsym(h, #name);                          \
    if (!p_##name) {                                                          \
        char msg[4600];                                                       \
        snprintf(msg, sizeof msg, "%s lacks %s (too old for this shim)", g_cupti_path, #name); \
        write_status(1, msg);                                                 \
        return 0;                                                             \
    }
    CUPTI_FUNCS(RESOLVE)
#undef RESOLVE
    write_status(0, g_cupti_path);
    return 1;
}

#define CUPTI_CALL(call)                                                      \
    do {                                                                      \
        CUptiResult _r = call;                                                \
        if (_r != CUPTI_SUCCESS) {                                            \
            const char *s = NULL;                                             \
            cuptiGetResultString(_r, &s);                                     \
            fprintf(stderr, "chronon-cupti: %s failed: %s\n", #call, s);      \
        }                                                                     \
    } while (0)

// The ring is built as a temp file and renamed so the profiler never maps
// a half-initialized one.
static void map_notice_ring(void) {
    const char *dir = getenv("CHRONON_GPU_TRACE");
    if (!dir || !*dir) return;
    char path[4096], tmp[4096];
    snprintf(path, sizeof path, "%s/%d.notice", dir, (int)getpid());
    snprintf(tmp, sizeof tmp, "%s/%d.notice.tmp", dir, (int)getpid());
    size_t len = sizeof(NoticeHeader) + NOTICE_CAPACITY * sizeof(NoticeEntry);
    int fd = open(tmp, O_RDWR | O_CREAT | O_TRUNC, 0600);
    if (fd < 0) return;
    if (ftruncate(fd, (off_t)len) != 0) { close(fd); unlink(tmp); return; }
    void *base = mmap(NULL, len, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
    close(fd);
    if (base == MAP_FAILED) { unlink(tmp); return; }
    NoticeHeader *h = base;
    memset(h, 0, sizeof *h);
    atomic_store_explicit(&h->magic, NOTICE_MAGIC, memory_order_release);
    if (rename(tmp, path) != 0) { munmap(base, len); unlink(tmp); return; }
    g_notice = h;
    g_notice_entries = (NoticeEntry *)((char *)base + sizeof(NoticeHeader));
}

static void notify_launch(uint32_t correlation) {
    if (!g_notice) return;
    uint64_t now = monotonic_ns();
    if (now - t_last_notice_ns < NOTICE_INTERVAL_NS) return;
    t_last_notice_ns = now;
    if (!t_tid) t_tid = (uint32_t)syscall(SYS_gettid);
    pthread_mutex_lock(&g_notice_lock);
    uint32_t write = atomic_load_explicit(&g_notice->write, memory_order_relaxed);
    uint32_t read = atomic_load_explicit(&g_notice->read, memory_order_acquire);
    if ((uint32_t)(write - read) >= NOTICE_CAPACITY) {
        pthread_mutex_unlock(&g_notice_lock);
        return;
    }
    NoticeEntry *e = &g_notice_entries[write % NOTICE_CAPACITY];
    atomic_store_explicit(&e->tid, t_tid, memory_order_relaxed);
    atomic_store_explicit(&e->correlation, correlation, memory_order_relaxed);
    atomic_store_explicit(&e->launch_ts_ns, now, memory_order_relaxed);
    atomic_store_explicit(&g_notice->write, write + 1, memory_order_release);
    pthread_mutex_unlock(&g_notice_lock);
    atomic_fetch_add_explicit(&g_notice->futex, 1, memory_order_release);
    syscall(SYS_futex, &g_notice->futex, FUTEX_WAKE, 1, NULL, NULL, 0);
}

// ---- activity records ----------------------------------------------------
static void write_record(const Record *r) {
    fwrite(r, sizeof *r, 1, g_out);
}

// Status for the profiler: where CUPTI came from, or why there is none.
static void write_status(int error, const char *message) {
    if (!g_out) return;
    Record r = {0};
    r.kind = REC_STATUS;
    r.copy_kind = (uint8_t)(error != 0);
    uint32_t len = (uint32_t)strlen(message);
    r.bytes = len;
    pthread_mutex_lock(&g_lock);
    write_record(&r);
    fwrite(message, 1, len, g_out);
    static const char zeros[8] = {0};
    uint32_t padlen = (8 - (len % 8)) % 8;
    if (padlen) fwrite(zeros, 1, padlen, g_out);
    fflush(g_out);
    pthread_mutex_unlock(&g_lock);
}

// Interns kernel names. Names come from CUPTI's own string pool and are
// stable for the life of the process, so pointer identity is enough.
typedef struct { const char *ptr; uint32_t id; } NameEntry;
static NameEntry g_names[4096];
static size_t g_name_count;

static uint32_t intern_name(const char *name) {
    if (!name) name = "<unknown>";
    for (size_t i = 0; i < g_name_count; i++) {
        if (g_names[i].ptr == name) return g_names[i].id;
    }
    uint32_t id = g_next_string++;
    uint32_t len = (uint32_t)strlen(name);
    Record r = {0};
    r.kind = REC_STRING;
    r.name_id = id;
    r.bytes = len;
    write_record(&r);
    fwrite(name, 1, len, g_out);
    static const char zeros[8] = {0};
    uint32_t padlen = (8 - (len % 8)) % 8;
    if (padlen) fwrite(zeros, 1, padlen, g_out);
    if (g_name_count < sizeof g_names / sizeof g_names[0]) {
        g_names[g_name_count].ptr = name;
        g_names[g_name_count].id = id;
        g_name_count++;
    }
    return id;
}

static void handle_record(CUpti_Activity *rec) {
    Record r = {0};
    switch (rec->kind) {
    case CUPTI_ACTIVITY_KIND_CONCURRENT_KERNEL:
    case CUPTI_ACTIVITY_KIND_KERNEL: {
        CUpti_ActivityKernel13 *k = (CUpti_ActivityKernel13 *)rec;
        r.kind = REC_KERNEL;
        r.device = k->deviceId;
        r.context = k->contextId;
        r.stream = k->streamId;
        r.correlation = k->correlationId;
        r.start = k->start;
        r.end = k->end;
        r.name_id = intern_name(k->name);
        break;
    }
    case CUPTI_ACTIVITY_KIND_MEMCPY: {
        CUpti_ActivityMemcpy7 *m = (CUpti_ActivityMemcpy7 *)rec;
        r.kind = REC_MEMCPY;
        r.copy_kind = m->copyKind;
        r.device = m->deviceId;
        r.context = m->contextId;
        r.stream = m->streamId;
        r.correlation = m->correlationId;
        r.start = m->start;
        r.end = m->end;
        r.bytes = m->bytes;
        break;
    }
    case CUPTI_ACTIVITY_KIND_MEMSET: {
        CUpti_ActivityMemset5 *m = (CUpti_ActivityMemset5 *)rec;
        r.kind = REC_MEMSET;
        r.device = m->deviceId;
        r.context = m->contextId;
        r.stream = m->streamId;
        r.correlation = m->correlationId;
        r.start = m->start;
        r.end = m->end;
        r.bytes = m->bytes;
        break;
    }
    case CUPTI_ACTIVITY_KIND_RUNTIME:
    case CUPTI_ACTIVITY_KIND_DRIVER: {
        CUpti_ActivityAPI *a = (CUpti_ActivityAPI *)rec;
        r.kind = REC_API;
        r.cbid = (uint16_t)a->cbid;
        r.copy_kind = rec->kind == CUPTI_ACTIVITY_KIND_DRIVER;
        r.correlation = a->correlationId;
        r.thread = a->threadId;
        r.start = a->start;
        r.end = a->end;
        break;
    }
    default:
        return;
    }
    write_record(&r);
}

static void CUPTIAPI buffer_requested(uint8_t **buffer, size_t *size,
                                      size_t *max_records) {
    *buffer = malloc(BUF_SIZE);
    *size = *buffer ? BUF_SIZE : 0;
    *max_records = 0;
}

static void CUPTIAPI buffer_completed(CUcontext ctx, uint32_t stream_id,
                                      uint8_t *buffer, size_t size,
                                      size_t valid_size) {
    (void)size;
    CUpti_Activity *rec = NULL;
    pthread_mutex_lock(&g_lock);
    for (;;) {
        CUptiResult st = cuptiActivityGetNextRecord(buffer, valid_size, &rec);
        if (st == CUPTI_SUCCESS) {
            handle_record(rec);
        } else if (st == CUPTI_ERROR_MAX_LIMIT_REACHED) {
            break;
        } else {
            CUPTI_CALL(st);
            break;
        }
    }
    size_t dropped = 0;
    cuptiActivityGetNumDroppedRecords(ctx, stream_id, &dropped);
    if (dropped) fprintf(stderr, "chronon-cupti: dropped %zu records\n", dropped);
    fflush(g_out);
    pthread_mutex_unlock(&g_lock);
    free(buffer);
}

static void at_exit_flush(void) {
    CUPTI_CALL(cuptiActivityFlushAll(1));
    pthread_mutex_lock(&g_lock);
    if (g_out) { fflush(g_out); fclose(g_out); g_out = NULL; }
    pthread_mutex_unlock(&g_lock);
}

// ---- launch callbacks ----------------------------------------------------
static const CUpti_CallbackId RUNTIME_LAUNCHES[] = {
    CUPTI_RUNTIME_TRACE_CBID_cudaLaunchKernel_v7000,
    CUPTI_RUNTIME_TRACE_CBID_cudaLaunchKernel_ptsz_v7000,
    CUPTI_RUNTIME_TRACE_CBID_cudaLaunchKernelExC_v11060,
    CUPTI_RUNTIME_TRACE_CBID_cudaLaunchKernelExC_ptsz_v11060,
    CUPTI_RUNTIME_TRACE_CBID___cudaLaunchKernel_v13000,
    CUPTI_RUNTIME_TRACE_CBID___cudaLaunchKernel_ptsz_v13000,
    CUPTI_RUNTIME_TRACE_CBID_cudaGraphLaunch_v10000,
    CUPTI_RUNTIME_TRACE_CBID_cudaGraphLaunch_ptsz_v10000,
    CUPTI_RUNTIME_TRACE_CBID_cudaMemcpyAsync_v3020,
    CUPTI_RUNTIME_TRACE_CBID_cudaMemsetAsync_v3020,
};
static const CUpti_CallbackId DRIVER_LAUNCHES[] = {
    CUPTI_DRIVER_TRACE_CBID_cuLaunchKernel,
    CUPTI_DRIVER_TRACE_CBID_cuLaunchKernel_ptsz,
    CUPTI_DRIVER_TRACE_CBID_cuLaunchKernelEx,
    CUPTI_DRIVER_TRACE_CBID_cuGraphLaunch,
};

static void CUPTIAPI on_callback(void *userdata, CUpti_CallbackDomain domain,
                                 CUpti_CallbackId cbid, const void *cbdata) {
    (void)userdata; (void)domain; (void)cbid;
    const CUpti_CallbackData *cbinfo = cbdata;
    // Only launch cbids are subscribed; at entry the thread's stack is
    // still the launching one.
    if (cbinfo->callbackSite == CUPTI_API_ENTER) notify_launch(cbinfo->correlationId);
}

static int has_prefix(const char *s, const char *prefix) {
    return strncmp(s, prefix, strlen(prefix)) == 0;
}

// Activity records for the API calls that enqueue device work only: they
// carry the correlation id that pairs with the kernel. Enabling the whole
// RUNTIME/DRIVER kinds would record every cudaGetDevice too. Selecting by
// name keeps this right when a CUDA release adds launch entry points.
static void enable_launch_api_records(void) {
    for (CUpti_CallbackId id = 1; id < CUPTI_DRIVER_TRACE_CBID_SIZE; id++) {
        const char *name = NULL;
        if (cuptiGetCallbackName(CUPTI_CB_DOMAIN_DRIVER_API, id, &name) != CUPTI_SUCCESS || !name)
            continue;
        if (has_prefix(name, "cuLaunch") || has_prefix(name, "cuGraphLaunch") ||
            has_prefix(name, "cuMemcpy") || has_prefix(name, "cuMemset"))
            cuptiActivityEnableDriverApi(id, 1);
    }
    for (CUpti_CallbackId id = 1; id < CUPTI_RUNTIME_TRACE_CBID_SIZE; id++) {
        const char *name = NULL;
        if (cuptiGetCallbackName(CUPTI_CB_DOMAIN_RUNTIME_API, id, &name) != CUPTI_SUCCESS || !name)
            continue;
        if (has_prefix(name, "cudaLaunch") || has_prefix(name, "__cudaLaunch") ||
            has_prefix(name, "cudaGraphLaunch") || has_prefix(name, "cudaMemcpy") ||
            has_prefix(name, "cudaMemset"))
            cuptiActivityEnableRuntimeApi(id, 1);
    }
}

int InitializeInjection(void) {
    static int initialized;
    if (initialized) return 1;
    initialized = 1;

    const char *dir = getenv("CHRONON_GPU_TRACE");
    if (!dir || !*dir) {
        fprintf(stderr, "chronon-cupti: CHRONON_GPU_TRACE not set, disabled\n");
        return 1;
    }
    char path[4096];
    snprintf(path, sizeof path, "%s/%d.bin", dir, (int)getpid());
    g_out = fopen(path, "wb");
    if (!g_out) {
        fprintf(stderr, "chronon-cupti: cannot open %s\n", path);
        return 1;
    }
    setvbuf(g_out, NULL, _IOFBF, 1 << 20);

    struct timespec mono, real;
    clock_gettime(CLOCK_MONOTONIC, &mono);
    clock_gettime(CLOCK_REALTIME, &real);
    uint64_t hdr[4];
    memcpy(hdr, "CHRGPU01", 8);
    hdr[1] = (uint64_t)getpid();
    hdr[2] = (uint64_t)real.tv_sec * 1000000000ull + real.tv_nsec;
    hdr[3] = (uint64_t)mono.tv_sec * 1000000000ull + mono.tv_nsec;
    fwrite(hdr, sizeof hdr, 1, g_out);
    // The profiler learns the file exists from the header; do not hold it
    // back until the first flush.
    fflush(g_out);
    // CUPTI is resolved only now, so the profiler always learns that the
    // shim itself loaded, and gets a status record saying what happened.
    if (!resolve_cupti()) return 1;

    // OS thread ids so launches can be matched to the profiler's samples.
    CUPTI_CALL(cuptiSetThreadIdType(CUPTI_ACTIVITY_THREAD_ID_TYPE_SYSTEM));
    CUPTI_CALL(cuptiActivityRegisterTimestampCallback(monotonic_ns));
    CUPTI_CALL(cuptiActivityRegisterCallbacks(buffer_requested, buffer_completed));
    CUPTI_CALL(cuptiActivityEnable(CUPTI_ACTIVITY_KIND_CONCURRENT_KERNEL));
    CUPTI_CALL(cuptiActivityEnable(CUPTI_ACTIVITY_KIND_MEMCPY));
    CUPTI_CALL(cuptiActivityEnable(CUPTI_ACTIVITY_KIND_MEMSET));
    enable_launch_api_records();

    map_notice_ring();
    if (g_notice) {
        CUPTI_CALL(cuptiSubscribe(&g_subscriber, on_callback, NULL));
        for (size_t i = 0; i < sizeof RUNTIME_LAUNCHES / sizeof RUNTIME_LAUNCHES[0]; i++)
            CUPTI_CALL(cuptiEnableCallback(1, g_subscriber, CUPTI_CB_DOMAIN_RUNTIME_API, RUNTIME_LAUNCHES[i]));
        for (size_t i = 0; i < sizeof DRIVER_LAUNCHES / sizeof DRIVER_LAUNCHES[0]; i++)
            CUPTI_CALL(cuptiEnableCallback(1, g_subscriber, CUPTI_CB_DOMAIN_DRIVER_API, DRIVER_LAUNCHES[i]));
    }
    CUPTI_CALL(cuptiActivityFlushPeriod(FLUSH_PERIOD_MS));
    atexit(at_exit_flush);
    return 1;
}
