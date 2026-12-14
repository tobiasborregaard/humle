#include <stdlib.h>
#include "list.h"
#include "util.h"

static struct node *new_node(int value) {
    struct node *n = malloc(sizeof *n);
    n->value = value;
    n->next = NULL;
    return n;
}

size_t list_push(List *l, int value) {
    struct node *n = new_node(value);
    n->next = l->head;
    l->head = n;
    return ++l->len;
}

void list_sort(List *l, enum order o) {
    (void)l;
    (void)o;
}
