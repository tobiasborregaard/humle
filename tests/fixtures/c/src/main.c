#include <stdio.h>
#include "list.h"
#include "util.h"

int main(void) {
    List l = {NULL, 0};
    struct node n = {1, NULL};
    list_push(&l, clamp(n.value, 0, LIST_MAX));
    printf("%zu\n", LIST_LEN(&l));
    return 0;
}
