# System call ABI

## Register usage
### RISC-V64

| Register | Purpose       |
|----------|-------------- |
| `a7`     | Syscall number|
| `a0`     | Argument 0    |
| `a1`     | Argument 1    |
| `a2`     | Argument 2    |
| `a3`     | Argument 3    |
| `a0`     | Return value  |

### ARM64

| Register | Purpose       |
|----------|---------------|
| `x8`     | Syscall number|
| `x0`     | Argument 0    |
| `x1`     | Argument 1    |
| `x2`     | Argument 2    |
| `x3`     | Argument 3    |
| `x0`     | Return value  |

## System call table

| ID   | Name    | Argument 0 | Argument 1 | Argument 2 | Argument 3 | Return value |
|------|---------|------------|------------|------------|------------|--------------|
| 0    | exit    | Exit code  | -          | -          | -          | -            |
| 1    | open    | Path string pointer     | -          | -          | -            | File descriptor, `-1` for any error. |
| 2    | read    | File descriptor         | Buffer pointer          | Length of buffer | -            | Length of bytes to read, `-1` for any error.          |
| 3    | write   | File descriptor         | Buffer pointer          | Length of buffer | -            | Length of written bytes, `-1` for any error.          |
| 4    | lseek   | File descriptor         | Position   | -          | -          | `0` for success, `-1` for any error|
| 5    | close   | File descriptor         | -          | -          | -            | `0` for success, `-1` for any error|
| 6    | sleep   | Timestamp  in nanosecond| -          | -          | -            | -            |
| 7    | fork    | -          | -          | -          | -          | Child PID for parent process, `0` for child process|
| 8    | uname   | UTS buffer pointer      | -          | -          | -          | -          |
| 9    | getpid  | -          | -          | -          | -          | Current PID |
| 9    | getppid | -          | -          | -          | -          | Current PPID |

## UTS struct

The UTS struct used in `uname` syscall is defined as follow:
```c
struct utsname {
    char sysname[65];
    char nodename[65];
    char release[65];
    char version[65];
    char machine[65];
};
```
