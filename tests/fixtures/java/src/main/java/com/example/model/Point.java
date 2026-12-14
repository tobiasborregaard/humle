package com.example.model;

/** An immutable point. */
public record Point(int x, int y) {
    public Point {
        if (x < 0) throw new IllegalArgumentException();
    }

    public int sum() {
        return x + y;
    }
}
