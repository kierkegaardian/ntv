/* Qualification-only Linux x86_64 exec syscall tracer; never shipped. */
#define _GNU_SOURCE
#include <sys/ptrace.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <sys/user.h>
#include <sys/syscall.h>
#include <unistd.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <errno.h>
static void pathname(pid_t pid, unsigned long address) {
    char text[4096]; size_t n = 0;
    while (n + sizeof(long) < sizeof(text)) {
        errno = 0; long word = ptrace(PTRACE_PEEKDATA, pid, address + n, 0);
        if (errno) break;
        for (size_t i = 0; i < sizeof(long); ++i) {
            text[n++] = ((char *)&word)[i];
            if (!text[n-1]) goto done;
        }
    }
    text[n] = 0;
done:
    fprintf(stderr, "EXEC %s\n", text);
}
int main(int argc, char **argv) {
    if (argc < 2) return 125;
    pid_t child = fork();
    if (child < 0) return 125;
    if (!child) {
        if (ptrace(PTRACE_TRACEME, 0, 0, 0)) _exit(125);
        raise(SIGSTOP); execv(argv[1], argv+1); _exit(126);
    }
    int status, result = 125;
    if (waitpid(child, &status, 0) != child) return 125;
    long flags = PTRACE_O_TRACESYSGOOD | PTRACE_O_TRACEFORK | PTRACE_O_TRACEVFORK |
                 PTRACE_O_TRACECLONE | PTRACE_O_EXITKILL;
    if (ptrace(PTRACE_SETOPTIONS, child, 0, flags)) return 125;
    ptrace(PTRACE_SYSCALL, child, 0, 0);
    for (;;) {
        pid_t pid = waitpid(-1, &status, __WALL);
        if (pid < 0) { if (errno == EINTR) continue; break; }
        if (WIFEXITED(status) || WIFSIGNALED(status)) {
            if (pid == child) result = WIFEXITED(status) ? WEXITSTATUS(status) : 128+WTERMSIG(status);
            continue;
        }
        if (WSTOPSIG(status) == (SIGTRAP | 0x80)) {
            struct user_regs_struct regs;
            if (ptrace(PTRACE_GETREGS, pid, 0, &regs)) return 125;
            /* x86 syscall entry has rax=-ENOSYS; log attempts, not just successes. */
            if ((long)regs.rax == -ENOSYS && (regs.orig_rax == SYS_execve || regs.orig_rax == SYS_execveat))
                pathname(pid, regs.orig_rax == SYS_execve ? regs.rdi : regs.rsi);
        }
        int sig = WSTOPSIG(status);
        if (sig == SIGTRAP || sig == (SIGTRAP|0x80) || sig == SIGSTOP) sig = 0;
        if (ptrace(PTRACE_SYSCALL, pid, 0, sig) && errno != ESRCH) return 125;
    }
    return result;
}
