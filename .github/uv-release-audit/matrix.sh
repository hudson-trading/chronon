set -euo pipefail
uv_bin="$1"
audit="$2"
mkdir -p "$audit/logs"
printf '%s\n' 3.12 3.13 3.14 3.14t 3.15 3.15t | xargs -P 3 -I '{}' bash -c '
    if bash "$2/check_uv.sh" "$1" "$2" "$3" > "$2/logs/$3.log" 2>&1; then
        printf "PASS %s\n" "$3"
    else
        printf "FAIL %s\n" "$3"
        tail -28 "$2/logs/$3.log"
        exit 1
    fi
' audit-case "$uv_bin" "$audit" '{}'

