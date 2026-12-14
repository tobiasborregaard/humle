package com.example.model;

import java.util.List;

/** A registered user. */
public class User {
    public static final int MAX_NAME = 64;
    private final String name;
    protected List<String> roles;

    /** Creates a user. */
    public User(String name) {
        this.name = name;
    }

    /** The display name. */
    @Override
    public String toString() {
        return name; // not "roles"
    }

    public String getName() {
        return name;
    }

    /** Kinds of users. */
    public enum Role {
        ADMIN("a"),
        GUEST("g");

        private final String code;

        Role(String code) {
            this.code = code;
        }
    }

    static class Cache {
        void clear() {}
    }
}
