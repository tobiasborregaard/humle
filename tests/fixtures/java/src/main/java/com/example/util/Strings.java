package com.example.util;

import com.example.model.User;

public final class Strings {
    private Strings() {}

    public static String greet(User user, String greeting) {
        return greeting + ", " + user.getName();
    }
}
