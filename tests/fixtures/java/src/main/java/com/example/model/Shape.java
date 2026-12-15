package com.example.model;

public interface Shape {
    double area();

    default String label() {
        return "shape";
    }
}
