package models

import "fmt"

// User is a customer.
type User struct {
	Name  string
	Age   int
	Email string `json:"email"`
}

// ID identifies a user.
type ID = string

// MaxAge is the oldest accepted age.
const MaxAge = 150

var defaultName = "anon"

// NewUser makes a user.
func NewUser(name string, age int) *User {
	return &User{Name: name, Age: age}
}

// Greet says hello.
func (u *User) Greet() string {
	return fmt.Sprintf("hi %s", u.Name)
}
