<?php

// A small stand-in for Eloquent and its date: the parts these tests name. It is not the
// framework. A stop folder never runs, so the methods only need to exist.

namespace Illuminate\Database\Eloquent;

abstract class Model
{
    public function __get(string $key): mixed
    {
        return null;
    }

    /**
     * @return Builder<static>
     */
    public static function query(): Builder
    {
        return new Builder();
    }
}

/**
 * @template TModel of Model
 */
final class Builder
{
    /**
     * @return $this
     */
    public function where(string $column, mixed $operator, mixed $value = null): static
    {
        return $this;
    }

    /**
     * @return $this
     */
    public function whereNull(string $column): static
    {
        return $this;
    }

    /**
     * @return $this
     */
    public function whereNotNull(string $column): static
    {
        return $this;
    }

    /**
     * @return TModel|null
     */
    public function first(): ?Model
    {
        return null;
    }
}

namespace Illuminate\Support;

class Carbon extends \DateTime
{
}
