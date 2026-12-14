package store

import "example.com/shop/models"

// Store keeps users.
type Store interface {
	Get(id models.ID) (*models.User, error)
	Put(u *models.User) error
}

type MemStore struct {
	users map[models.ID]*models.User
}

func New() *MemStore {
	return &MemStore{users: map[models.ID]*models.User{}}
}

func (s *MemStore) Get(id models.ID) (*models.User, error) {
	return s.users[id], nil
}

func (s *MemStore) Put(u *models.User) error {
	s.users[u.Name] = u
	return nil
}
