<?php

// A small stand-in for Eloquent and its date: the parts these tests name. It is not the
// framework.

namespace Illuminate\Database\Eloquent;

abstract class Model
{
    public function __get(string $key): mixed
    {
        return null;
    }

    public function save(): bool
    {
        return true;
    }

    /**
     * @param array<string, mixed> $attributes
     */
    public static function create(array $attributes): static
    {
        return new static();
    }
}

namespace Illuminate\Support;

class Carbon extends \DateTime
{
    public function addDay(): static
    {
        return $this;
    }
}
