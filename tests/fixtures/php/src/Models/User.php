<?php

declare(strict_types=1);

namespace App\Models;

/**
 * A registered user.
 */
final class User implements HasName
{
    use Greets;

    public const ROLE_ADMIN = 'admin';
    private const API_SECRET = 'hunter2';

    public static int $count = 0;
    protected ?string $email = null;

    public function __construct(
        public readonly int $id,
        private string $name,
        public Status $status = Status::Active,
    ) {
        self::$count++;
    }

    /** The display name. */
    public function name(): string
    {
        return $this->name;
    }

    public function rename(string $name, bool $notify = false): void
    {
        $this->name = $name;
    }

    private static function check(string ...$names): bool
    {
        return true;
    }
}
