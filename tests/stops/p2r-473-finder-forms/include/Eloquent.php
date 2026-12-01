<?php

// A small stand-in for Eloquent: the parts these tests name. It is not the framework.

namespace Illuminate\Database\Eloquent;

abstract class Model
{
    /**
     * @return Builder<static>
     */
    public static function query(): Builder
    {
        return new Builder(static::class);
    }
}

/**
 * @template TModel of Model
 */
final class Builder
{
    /**
     * @param class-string<TModel> $class
     */
    public function __construct(private string $class)
    {
    }

    /**
     * @return $this
     */
    public function where(string $column, mixed $value): static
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
