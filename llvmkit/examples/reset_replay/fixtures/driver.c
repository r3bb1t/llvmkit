#include <stdio.h>
#include <string.h>

#ifdef CHECK
extern int reset_replay(int input, int expected);
#else
extern int reset_replay(int input);
#endif

int main(int argc, char **argv) {
    int repeated = argc == 2 && strcmp(argv[1], "repeated") == 0;
#ifdef CHECK
    if (repeated && reset_replay(1, 15) != 0)
        return 1;
    if (reset_replay(4, 25) == 0)
        return 1;
    return reset_replay(4, 24);
#else
    if (repeated && reset_replay(1) != 15)
        return 1;
    printf("%d\n", reset_replay(4));
    return 0;
#endif
}
