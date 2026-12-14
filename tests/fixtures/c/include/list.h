#ifndef LIST_H
#define LIST_H

#include <stddef.h>

#define LIST_MAX 64
#define LIST_LEN(l) ((l)->len)

/* A singly linked list node. */
struct node {
    int value;
    struct node *next;
};

typedef struct {
    struct node *head;
    size_t len;
} List;

enum order { ASC, DESC };

/** Appends a value; returns the new length. */
size_t list_push(List *l, int value);
void list_sort(List *l, enum order o);

#endif
