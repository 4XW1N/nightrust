// Blood cannot take the address of its own functions, and Windows wants addresses for its callbacks.
#include <stdint.h>
int32_t nightrust_query(uint64_t, uint64_t, uint64_t);
uint32_t nightrust_count(uint64_t);
int32_t nightrust_media_key(uint64_t, uint64_t, uint64_t);
int32_t nightrust_view(uint64_t, uint64_t, uint64_t);
int32_t nightrust_option_query(uint64_t, uint64_t, uint64_t);
int32_t nightrust_option_flags(uint64_t, uint64_t);
int32_t nightrust_option_version(uint64_t, uint64_t);
int32_t nightrust_option_nothing(uint64_t, uint64_t);
int32_t nightrust_option_on(uint64_t, uint64_t);
int32_t nightrust_option_set(uint64_t, uint64_t);
int64_t nightrust_window(uint64_t, uint32_t, uint64_t, int64_t);
int32_t nightrust_display(uint64_t, uint64_t, uint64_t, int64_t);
uint64_t nr_callback(uint32_t n) {
    switch (n) {
    case 0: return (uint64_t)(uintptr_t)nightrust_query;
    case 1: return (uint64_t)(uintptr_t)nightrust_count;
    case 2: return (uint64_t)(uintptr_t)nightrust_media_key;
    case 3: return (uint64_t)(uintptr_t)nightrust_view;
    case 4: return (uint64_t)(uintptr_t)nightrust_option_query;
    case 5: return (uint64_t)(uintptr_t)nightrust_option_flags;
    case 6: return (uint64_t)(uintptr_t)nightrust_option_version;
    case 7: return (uint64_t)(uintptr_t)nightrust_option_nothing;
    case 8: return (uint64_t)(uintptr_t)nightrust_option_on;
    case 9: return (uint64_t)(uintptr_t)nightrust_option_set;
    case 10: return (uint64_t)(uintptr_t)nightrust_window;
    case 11: return (uint64_t)(uintptr_t)nightrust_display;
    default: return 0;
    }
}

// The eight workers in main.blood each keep a thread for as long as NightRust runs, and Blood makes only as many threads
// as the PC has cores. Blood reads the number before main begins, so it is set earlier than that.
#include <stdlib.h>
static void enough_threads(void) {
    if (!getenv("BLOOD_THREADS")) _putenv_s("BLOOD_THREADS", "16");
}
#pragma section(".CRT$XCU", read)
__declspec(allocate(".CRT$XCU")) void (*nightrust_threads)(void) = enough_threads;
#pragma comment(linker, "/include:nightrust_threads")
