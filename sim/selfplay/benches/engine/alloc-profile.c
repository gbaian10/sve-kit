/* Linux/glibc allocation tracing for the serial benchmark's marked regions. */
#define _GNU_SOURCE
#include <execinfo.h>
#include <inttypes.h>
#include <link.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/syscall.h>
#include <unistd.h>

extern void *__libc_malloc(size_t);
extern void *__libc_calloc(size_t, size_t);
extern void *__libc_realloc(void *, size_t);
extern void *__libc_memalign(size_t, size_t);
extern void __libc_free(void *);

static FILE *output;
static uintptr_t text_base, text_start, text_end;
static _Thread_local unsigned active;
static _Thread_local uint64_t count[5], bytes[4], random_state = 0x29497081883a7b45;
static const char *const kinds[] = {"malloc", "calloc", "realloc", "aligned", "free"};

static int locate_main(struct dl_phdr_info *info, size_t size, void *unused)
{
    (void)size;
    (void)unused;
    if (info->dlpi_name[0] != '\0') {
        return 0;
    }
    text_base = info->dlpi_addr;
    for (size_t i = 0; i < info->dlpi_phnum; i++) {
        const ElfW(Phdr) *segment = &info->dlpi_phdr[i];
        if (segment->p_type == PT_LOAD && (segment->p_flags & PF_X)) {
            text_start = text_base + segment->p_vaddr;
            text_end = text_start + segment->p_memsz;
            return 1;
        }
    }
    return 0;
}

__attribute__((constructor))
static void start(void)
{
    const char *path = getenv("SVE_ALLOC_LOG");
    if (path == NULL) {
        return;
    }
    output = fopen(path, "w");
    if (output == NULL) {
        _exit(75);
    }
    dl_iterate_phdr(locate_main, NULL);
    void *warmup[4];
    backtrace(warmup, 4);
}

static void record(unsigned kind, size_t size)
{
    if (!active) {
        return;
    }
    count[kind]++;
    bytes[kind] += size;
    random_state ^= random_state << 13;
    random_state ^= random_state >> 7;
    random_state ^= random_state << 17;
    /* Keep counting every request; unwind only about one in 1024. */
    if ((random_state & 1023) != 0) {
        return;
    }

    active = 0;
    void *stack[192];
    int depth = backtrace(stack, 192);
    fprintf(output, "sample %s %zu", kinds[kind], size);
    for (int i = 0; i < depth; i++) {
        uintptr_t pc = (uintptr_t)stack[i];
        if (pc >= text_start && pc < text_end) {
            fprintf(output, " %" PRIxPTR, pc - text_base - 1);
        }
    }
    fputc('\n', output);
    active = 1;
}

void *malloc(size_t size)
{
    void *result = __libc_malloc(size);
    if (result != NULL) {
        record(0, size);
    }
    return result;
}

void *calloc(size_t count, size_t size)
{
    void *result = __libc_calloc(count, size);
    if (result != NULL) {
        record(1, count * size);
    }
    return result;
}

void *realloc(void *address, size_t size)
{
    void *result = __libc_realloc(address, size);
    if (result != NULL) {
        record(2, size);
    }
    return result;
}

void *aligned_alloc(size_t alignment, size_t size)
{
    void *result = __libc_memalign(alignment, size);
    if (result != NULL) {
        record(3, size);
    }
    return result;
}

int posix_memalign(void **address, size_t alignment, size_t size)
{
    // Keep libc's argument checks and error reporting.
    static int (*real)(void **, size_t, size_t);
    if (real == NULL) {
        real = dlsym(RTLD_NEXT, "posix_memalign");
    }
    int result = real(address, alignment, size);
    if (result == 0) {
        record(3, size);
    }
    return result;
}

void free(void *address)
{
    if (active && address != NULL) {
        count[4]++;
    }
    __libc_free(address);
}

ssize_t write(int fd, const void *buffer, size_t length)
{
    static const char begin[] = "SVE_ALLOC_START\n";
    static const char end[] = "SVE_ALLOC_STOP\n";
    if (output != NULL && fd == STDOUT_FILENO) {
        if (length == sizeof(begin) - 1 && memcmp(buffer, begin, length) == 0) {
            memset(count, 0, sizeof(count));
            memset(bytes, 0, sizeof(bytes));
            active = 1;
        } else if (length == sizeof(end) - 1 && memcmp(buffer, end, length) == 0) {
            active = 0;
            fprintf(output, "total");
            for (size_t i = 0; i < 5; i++) {
                fprintf(output, " %s=%" PRIu64, kinds[i], count[i]);
            }
            for (size_t i = 0; i < 4; i++) {
                fprintf(output, " %s_bytes=%" PRIu64, kinds[i], bytes[i]);
            }
            fputc('\n', output);
            fflush(output);
        }
    }
    return syscall(SYS_write, fd, buffer, length);
}
