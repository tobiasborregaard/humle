package com.example;

import com.example.model.*;
import com.example.util.Strings;
import static com.example.util.Strings.greet;

@SuppressWarnings("unused")
public class App {
    public static void main(String[] args) {
        User user = new User("ada");
        Point p = new Point(1, 2);
        System.out.println(Strings.greet(user, "hi") + p.sum());
        System.out.println(greet(user, "hello"));
    }
}
