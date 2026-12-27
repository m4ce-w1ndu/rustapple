/* Runs the cases for the test of the 68030 on a Linux system for the 68k, for
 * example under qemu-m68k, and writes down the results (REQ-MAINT-002).
 *
 * Usage: runner < cases > results
 *
 * See cases.py for the layout of the files.
 */
#define _GNU_SOURCE
#include <setjmp.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>

#define MEMORY ((uint8_t *)0x40000000)
#define CODE ((uint8_t *)0x50000000)
#define MEMORY_BYTES 4096
#define CODE_BYTES 32

struct state {
    uint32_t registers[16];
    uint32_t flags;
    uint32_t fpcr, fpsr;
    uint8_t floats[96];
};

struct state before, after;
uint32_t saved_stack;
void run_case(void);
void finish_case(void);

/* The registers are loaded last, and nothing after that changes the flags. */
__asm__(
    ".globl run_case\n"
    "run_case:\n"
    "  movem.l %d2-%d7/%a2-%a6,-(%sp)\n"
    "  move.l %sp,saved_stack\n"
    "  fmovem.x before+76,%fp0-%fp7\n"
    "  move.l before+68,%d0\n"
    "  fmove.l %d0,%fpcr\n"
    "  move.l before+72,%d0\n"
    "  fmove.l %d0,%fpsr\n"
    "  move.w before+66,%ccr\n"
    "  movem.l before,%d0-%d7/%a0-%a7\n"
    "  jmp 0x50000000\n"
    ".globl finish_case\n"
    "finish_case:\n"
    "  movem.l %d0-%d7/%a0-%a7,after\n"
    "  move.w %ccr,after+66\n"
    "  movea.l saved_stack,%sp\n"
    "  fmove.l %fpsr,%d0\n"
    "  move.l %d0,after+72\n"
    "  fmove.l %fpcr,%d0\n"
    "  move.l %d0,after+68\n"
    "  fmovem.x %fp0-%fp7,after+76\n"
    "  movem.l (%sp)+,%d2-%d7/%a2-%a6\n"
    "  rts\n");

static sigjmp_buf escape;

static void handle(int number) { siglongjmp(escape, number); }

int main(void) {
    static uint8_t stack[65536];
    stack_t other = {.ss_sp = stack, .ss_size = sizeof stack};
    sigaltstack(&other, 0);
    int signals[] = {SIGILL, SIGFPE, SIGSEGV, SIGBUS, SIGTRAP};
    for (int i = 0; i < 5; i++) {
        struct sigaction action = {.sa_handler = handle, .sa_flags = SA_ONSTACK};
        sigaction(signals[i], &action, 0);
    }
    mmap(MEMORY, MEMORY_BYTES, 3, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED, -1, 0);
    mmap(CODE, 4096, 7, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED, -1, 0);
    static uint8_t code[CODE_BYTES];
    while (fread(code, CODE_BYTES, 1, stdin) == 1) {
        if (fread(&before, sizeof before, 1, stdin) != 1 ||
            fread(MEMORY, MEMORY_BYTES, 1, stdin) != 1)
            return 1;
        memcpy(CODE, code, CODE_BYTES);
        memset(&after, 0, sizeof after);
        uint32_t signal = sigsetjmp(escape, 1);
        if (signal == 0)
            run_case();
        fwrite(&signal, 4, 1, stdout);
        fwrite(&after, sizeof after, 1, stdout);
        fwrite(MEMORY, MEMORY_BYTES, 1, stdout);
    }
    fprintf(stderr, "finish_case is at %p\n", (void *)finish_case);
    return 0;
}
