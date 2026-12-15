package models

type Role int

const (
	Admin Role = iota
	Guest
)

func (r Role) String() string {
	if r == Admin {
		return "admin"
	}
	return "guest"
}
