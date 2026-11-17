#include <assert.h>
#include <sys/ptrace.h>

extern void changing_frame_chain(int cut);

__attribute__((noinline)) static void outer_frames(void) {
    volatile char padding[16384];
    for (int i = 0; i < 16384; i++) {
        padding[i] = (char)i;
    }

    changing_frame_chain(1);
    changing_frame_chain(1);
    changing_frame_chain(1);
    changing_frame_chain(0);
    changing_frame_chain(0);

    assert(padding[1] == 1);
}

int main(void) {
    assert(ptrace(PTRACE_TRACEME, 0, 0, 0) == 0);
    outer_frames();
    return 0;
}
