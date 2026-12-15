<?php

namespace App\Services;

use App\Models\User;
use App\Models\{Status, HasName};

require_once __DIR__ . '/../helpers.php';

class UserService
{
    /** @var User[] */
    private array $users = [];

    public function add(int $id, string $name): User
    {
        $user = new User($id, $name);
        $this->users[] = $user;
        return $user;
    }

    public function ban(User $user): void
    {
        $user->rename(format_user($user->name(), $user->id), true);
        $user->status = Status::Banned;
    }

    public function names(): array
    {
        return array_map(fn (HasName $u) => $u->name(), $this->users);
    }
}
