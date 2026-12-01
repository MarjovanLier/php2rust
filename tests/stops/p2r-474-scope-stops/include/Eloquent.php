<?php

// A small stand-in for Eloquent: the parts these tests name. It is not the framework. A
// stop folder never runs, so the methods only need to exist.

namespace Illuminate\Database\Eloquent;

abstract class Model
{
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
    public function orWhere(string $column, mixed $value): static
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
}
