package main

import (
	"fmt"

	"example.com/shop/internal/store"
	m "example.com/shop/models"
)

func main() {
	s := store.New()
	u := m.NewUser("ada", 36)
	_ = s.Put(u)
	fmt.Println(u.Greet(), m.Admin)
}
