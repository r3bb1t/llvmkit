// Standalone Linux capability check for retired instructions in this process only.
#include <linux/perf_event.h>
#include <sys/syscall.h>
#include <unistd.h>
#include <cstdio>
int main() {
    perf_event_attr a{};
    a.size=sizeof(a); a.type=PERF_TYPE_HARDWARE; a.config=PERF_COUNT_HW_INSTRUCTIONS;
    a.exclude_kernel=1; a.exclude_hv=1; a.disabled=1;
    int fd=syscall(SYS_perf_event_open,&a,0,-1,-1,0);
    if(fd<0)std::perror("self instructions:u");
    else{ std::puts("available");close(fd); }
}
