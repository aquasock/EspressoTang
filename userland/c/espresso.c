// SPDX-License-Identifier: GPL-2.0-or-later
// newlib's calls into the system, and espresso.h. The kernel's side is
// kernel/src/syscall/table.rs, and the screen's kernel/src/screen/fb.rs.
#include "espresso.h"

#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <sys/times.h>
#include <sys/wait.h>
#include <unistd.h>

enum {
    READ = 0, WRITE = 1, OPEN = 2, CLOSE = 3, IOCTL = 4, EXIT = 5, SPAWN = 6,
    WAIT = 7, SEEK = 8, MKDIR = 9, UNLINK = 10, READDIR = 11, UPTIME = 12,
    KILL = 16, TIME = 23, DUP2 = 27, GETCWD = 29, GETPID = 32, GETPPID = 33, STAT = 34, RENAME = 38, SLEEP = 50,
    HEAP = 51, SYNC = 52,
};

static char *none[] = { NULL };
char **environ = none;

static long call(long number, long a, long b, long c, long d)
{
    register long a7 __asm__("a7") = number;
    register long a0 __asm__("a0") = a;
    register long a1 __asm__("a1") = b;
    register long a2 __asm__("a2") = c;
    register long a3 __asm__("a3") = d;
    __asm__ volatile("ecall" : "+r"(a0) : "r"(a7), "r"(a1), "r"(a2), "r"(a3) : "memory");
    return a0;
}

// The kernel's numbers are Linux's; newlib has some of its own.
static long checked(long result)
{
    if (result >= 0)
        return result;
    switch (-result) {
    case 36: errno = ENAMETOOLONG; break;
    case 39: errno = ENOTEMPTY; break;
    case 84: errno = EILSEQ; break;
    case 95: errno = EOPNOTSUPP; break;
    case 110: errno = ETIMEDOUT; break;
    default: errno = -result;
    }
    return -1;
}

ssize_t _read(int fd, void *to, size_t size) { return checked(call(READ, fd, (long)to, size, 0)); }
ssize_t _write(int fd, const void *from, size_t size) { return checked(call(WRITE, fd, (long)from, size, 0)); }
int _close(int fd) { return checked(call(CLOSE, fd, 0, 0, 0)); }
off_t _lseek(int fd, off_t to, int whence) { return checked(call(SEEK, fd, to, whence, 0)); }
int _getpid(void) { return call(GETPID, 0, 0, 0, 0); }
int dup2(int from, int to) { return checked(call(DUP2, from, to, 0, 0)); }
pid_t getppid(void) { return call(GETPPID, 0, 0, 0, 0); }
int _kill(int pid, int signal) { return checked(call(KILL, pid, signal, 0, 0)); }
int _unlink(const char *path) { return checked(call(UNLINK, (long)path, strlen(path), 0, 0)); }
int mkdir(const char *path, mode_t mode) { (void)mode; return checked(call(MKDIR, (long)path, strlen(path), 0, 0)); }

// There are no hard links. newlib's own rename would make one.
int _link(const char *from, const char *to)
{
    (void)from, (void)to;
    errno = EMLINK;
    return -1;
}

int rename(const char *from, const char *to)
{
    return checked(call(RENAME, (long)from, strlen(from), (long)to, strlen(to)));
}

void _exit(int status)
{
    for (;;)
        call(EXIT, status, 0, 0, 0);
}

int _open(const char *path, int flags, ...)
{
    long wanted = (flags & O_ACCMODE) + 1;      // 1 to read, 2 to write, 3 for both
    if (flags & O_CREAT)
        wanted |= 0x100;
    if (flags & O_APPEND)
        wanted |= 0x200;
    if (flags & O_TRUNC)
        wanted |= 0x400;
    if (flags & O_EXCL)
        wanted |= 0x800;
    return checked(call(OPEN, (long)path, strlen(path), wanted, 0));
}

int _stat(const char *path, struct stat *to)
{
    struct {
        uint64_t ino, size;
        uint16_t mode;
        uint8_t kind, links;
        uint16_t uid, gid;
        uint64_t changed;
    } got;
    // The kinds' codes: kernel/src/vfs/inode.rs, kind_code.
    static const mode_t kinds[] = { 0, S_IFREG, S_IFDIR, S_IFCHR, S_IFLNK, S_IFIFO };
    if (checked(call(STAT, (long)path, strlen(path), (long)&got, 0)) < 0)
        return -1;
    memset(to, 0, sizeof *to);
    to->st_ino = got.ino;
    to->st_size = got.size;
    to->st_mode = (got.mode & 07777) | (got.kind < 6 ? kinds[got.kind] : 0);
    to->st_nlink = got.links;
    to->st_uid = got.uid;
    to->st_gid = got.gid;
    to->st_mtime = got.changed;
    to->st_blksize = 4096;
    return 0;
}

int access(const char *path, int mode)
{
    struct stat is;
    (void)mode;
    return _stat(path, &is);
}

int rmdir(const char *path)
{
    struct stat is;
    if (_stat(path, &is) < 0)
        return -1;
    if (!S_ISDIR(is.st_mode)) {
        errno = ENOTDIR;
        return -1;
    }
    return _unlink(path);
}

char *getcwd(char *to, size_t size)
{
    const long length = checked(call(GETCWD, (long)to, size, 0, 0));
    if (length < 0)
        return NULL;
    if ((size_t)length >= size) {
        errno = ERANGE;
        return NULL;
    }
    to[length] = 0;
    return to;
}

void sync(void) { call(SYNC, 0, 0, 0, 0); }

// The kernel gives a directory's entries all at once, as many as fit: eight
// bytes of inode, one of kind, two of the name's length, and the name.
enum { ENTRY = 8 + 1 + 2, LONGEST = ENTRY + 255 };

struct DIR {
    struct dirent entry;
    long at, end;
    uint8_t data[];
};

DIR *opendir(const char *path)
{
    for (long size = 4096;; size *= 4) {
        DIR *dir = malloc(sizeof *dir + size);
        if (!dir)
            return NULL;
        dir->at = 0;
        dir->end = checked(call(READDIR, (long)path, strlen(path), (long)dir->data, size));
        if (dir->end >= 0 && size - dir->end > LONGEST)
            return dir;
        const int why = errno;
        const bool failed = dir->end < 0;
        free(dir);
        errno = why;
        if (failed)
            return NULL;
    }
}

struct dirent *readdir(DIR *dir)
{
    if (dir->at >= dir->end)
        return NULL;
    const uint8_t *from = dir->data + dir->at;
    const unsigned length = from[9] | from[10] << 8;
    const unsigned kept = length < sizeof dir->entry.d_name ? length : sizeof dir->entry.d_name - 1;
    uint32_t ino;
    memcpy(&ino, from, sizeof ino);
    dir->entry.d_ino = ino;
    dir->entry.d_type = from[8];
    memcpy(dir->entry.d_name, from + ENTRY, kept);
    dir->entry.d_name[kept] = 0;
    dir->at += ENTRY + length;
    return &dir->entry;
}

int closedir(DIR *dir)
{
    free(dir);
    return 0;
}

// Without the actions and attributes POSIX has.
int posix_spawn(pid_t *pid, const char *path, const posix_spawn_file_actions_t *actions,
                const posix_spawnattr_t *attributes, char *const argv[], char *const envp[])
{
    if (actions || attributes)
        return EINVAL;
    const int before = errno;
    const long got = checked(call(SPAWN, (long)path, strlen(path), (long)argv, (long)envp));
    const int why = errno;
    errno = before;
    if (got < 0)
        return why;
    if (pid)
        *pid = got;
    return 0;
}

// The kernel's status is the exit status itself, but for a stopped child.
pid_t waitpid(pid_t pid, int *status, int options)
{
    int got = 0;
    const long child = checked(call(WAIT, (long)&got, options, pid > 0 ? pid : 0, 0));
    if (child < 0 && errno == ENOENT)
        errno = ECHILD;
    if (child > 0 && status)
        *status = (options & WUNTRACED) && WIFSTOPPED(got) && got >> 8 ? got : (got & 0xff) << 8;
    return child;
}

// Its requests: kernel/src/tty.rs.
enum { TC_RAW = 0x7001, TC_ISATTY = 0x7004, FIONREAD = 0x541b };

int _isatty(int fd)
{
    if (call(IOCTL, fd, TC_ISATTY, 0, 0) == 1)
        return 1;
    errno = ENOTTY;
    return 0;
}

bool console_raw(bool raw) { return checked(call(IOCTL, 0, TC_RAW, raw, 0)) >= 0; }

int console_typed(void)
{
    const long typed = call(IOCTL, 0, FIONREAD, 0, 0);
    return typed > 0 ? typed : 0;
}

// The kernel has no call for this. The library asks to choose a buffer's size.
long bl616(const char *command, void *answer, size_t most)
{
    enum { CODE = 0x7101 };
    const int fd = open("/dev/bluetooth", O_RDWR);
    if (fd < 0)
        return -1;
    size_t all = 0;
    long got = write(fd, command, strlen(command));
    while (got > 0) {
        char some[512];
        got = read(fd, some, sizeof some);
        if (got > 0 && all < most)
            memcpy((char *)answer + all, some, (size_t)got < most - all ? (size_t)got : most - all);
        all += got > 0 ? got : 0;
    }
    int why = errno;
    if (got == 0 && call(IOCTL, fd, CODE, 0, 0) != 0) {
        got = -1;
        why = EIO;
    }
    close(fd);
    errno = why;
    return got < 0 ? -1 : (long)all;
}

int _fstat(int fd, struct stat *to)
{
    memset(to, 0, sizeof *to);
    to->st_blksize = 4096;
    if (_isatty(fd)) {
        to->st_mode = S_IFCHR | 0666;
        return 0;
    }
    to->st_mode = S_IFREG | 0644;
    const long at = call(SEEK, fd, 0, SEEK_CUR, 0);
    if (at >= 0) {
        to->st_size = call(SEEK, fd, 0, SEEK_END, 0);
        return checked(call(SEEK, fd, at, SEEK_SET, 0)) < 0 ? -1 : 0;
    }
    return 0;
}

int _gettimeofday(struct timeval *to, void *zone)
{
    int32_t now[2];
    (void)zone;
    if (checked(call(TIME, (long)now, 0, 0, 0)) < 0)
        return -1;
    to->tv_sec = now[0];
    to->tv_usec = now[1];
    return 0;
}

clock_t _times(struct tms *to)
{
    const clock_t now = (uint64_t)uptime_ms() * CLOCKS_PER_SEC / 1000;
    memset(to, 0, sizeof *to);
    to->tms_utime = now;
    return now;
}

const unsigned heap_size __attribute__((weak)) = 4 << 20;

// The kernel's blocks do not adjoin, so there is one, taken when it is needed.
void *_sbrk(ptrdiff_t more)
{
    static char *start, *end;
    if (!start) {
        const long got = checked(call(HEAP, heap_size, 0, 0, 0));
        if (got < 0)
            return (void *)-1;
        start = end = (char *)got;
    }
    if (more > start + heap_size - end || more < start - end) {
        errno = ENOMEM;
        return (void *)-1;
    }
    char *was = end;
    end += more;
    return was;
}

void sleep_ms(unsigned ms) { call(SLEEP, ms, 0, 0, 0); }
unsigned uptime_ms(void) { return call(UPTIME, 0, 0, 0, 0); }

enum { SCREEN_SIZE = 0x4600, SCREEN_PAGE = 0x4601, SCREEN_SHOW = 0x4602, SCREEN_LEAVE_BLACK = 0x4603 };

bool screen_open(struct screen *s)
{
    s->fd = open("/dev/fb", O_RDWR);
    if (s->fd < 0)
        return false;
    const long size = checked(call(IOCTL, s->fd, SCREEN_SIZE, 0, 0));
    const long page = size < 0 ? -1 : checked(call(IOCTL, s->fd, SCREEN_PAGE, 0, 0));
    if (page < 0) {
        const int why = errno;
        screen_close(s);
        errno = why;
        return false;
    }
    s->width = size >> 16;
    s->height = size & 0xffff;
    s->page = (uint32_t *)page;
    return true;
}

bool screen_show(struct screen *s)
{
    const long page = checked(call(IOCTL, s->fd, SCREEN_SHOW, 0, 0));
    if (page >= 0)
        s->page = (uint32_t *)page;
    return page >= 0;
}

void screen_close(struct screen *s)
{
    close(s->fd);
    s->fd = -1;
    s->page = NULL;
}

void screen_leave_black(struct screen *s)
{
    call(IOCTL, s->fd, SCREEN_LEAVE_BLACK, 0, 0);
    screen_close(s);
}

// A line for each pad, "off" or "buttons hat lx ly rx ry": kernel/src/input/mod.rs.
uint32_t pads_held(void)
{
    static const uint32_t ways[8] = {
        PAD_UP, PAD_UP | PAD_RIGHT, PAD_RIGHT, PAD_DOWN | PAD_RIGHT,
        PAD_DOWN, PAD_DOWN | PAD_LEFT, PAD_LEFT, PAD_UP | PAD_LEFT,
    };
    char text[241];
    const int fd = open("/dev/gamepad", O_RDONLY);
    if (fd < 0)
        return 0;
    const int n = read(fd, text, sizeof text - 1);
    close(fd);
    text[n > 0 ? n : 0] = 0;
    uint32_t held = 0;
    for (char *line = strtok(text, "\n"); line; line = strtok(NULL, "\n")) {
        unsigned buttons, hat, x, y;
        if (sscanf(line, "%x %u %u %u", &buttons, &hat, &x, &y) != 4)
            continue;
        held |= (buttons & 0x3fff) | (hat < 8 ? ways[hat] : 0);
        held |= (x < 16384 ? PAD_LEFT : x > 49152 ? PAD_RIGHT : 0) | (y < 16384 ? PAD_UP : y > 49152 ? PAD_DOWN : 0);
    }
    return held;
}

// kernel/src/sound/mod.rs
enum { SOUND_RATE = 0x5300, SOUND_VOLUME, SOUND_FINISH, SOUND_GAPS, SOUND_SPEAKER };

int sound_open(void) { return open("/dev/dsp", O_WRONLY); }
bool sound_rate(int sound, unsigned rate) { return checked(call(IOCTL, sound, SOUND_RATE, rate, 0)) >= 0; }
bool sound_volume(int sound, unsigned percent) { return checked(call(IOCTL, sound, SOUND_VOLUME, percent, 0)) >= 0; }
bool sound_speaker(int sound, unsigned percent) { return checked(call(IOCTL, sound, SOUND_SPEAKER, percent, 0)) >= 0; }
bool sound_finish(int sound) { return checked(call(IOCTL, sound, SOUND_FINISH, 0, 0)) >= 0; }

unsigned sound_gaps(int sound)
{
    const long gaps = checked(call(IOCTL, sound, SOUND_GAPS, 0, 0));
    return gaps < 0 ? 0 : gaps;
}
