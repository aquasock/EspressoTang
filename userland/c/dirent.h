// SPDX-License-Identifier: GPL-2.0-or-later
// newlib has none for a system it does not know.
#ifndef _DIRENT_H_
#define _DIRENT_H_

#include <sys/types.h>

// The kernel's kinds: kernel/src/vfs/inode.rs, kind_code.
enum { DT_UNKNOWN = 0, DT_REG = 1, DT_DIR = 2, DT_CHR = 3, DT_LNK = 4, DT_FIFO = 5 };
#define DT_REG DT_REG
#define DT_DIR DT_DIR

struct dirent {
    ino_t d_ino;
    unsigned char d_type;
    char d_name[256];
};

typedef struct DIR DIR;

DIR *opendir(const char *path);
struct dirent *readdir(DIR *);
int closedir(DIR *);

#endif
