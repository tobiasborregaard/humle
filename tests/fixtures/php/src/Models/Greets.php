<?php

namespace App\Models;

trait Greets
{
    public function greet(): string
    {
        return 'Hello, ' . $this->name();
    }
}
