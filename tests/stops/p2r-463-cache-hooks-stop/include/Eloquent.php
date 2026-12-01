<?php

// A small stand-in for Eloquent: the parts these tests name. It is not the framework. As in
// Laravel, the model has no static create: __callStatic forwards it to a query.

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

    /**
     * @param list<mixed> $arguments
     */
    public static function __callStatic(string $method, array $arguments): mixed
    {
        return static::query()->$method(...$arguments);
    }

    // The event hook a model registers in booted(); the stand-in never fires it.
    public static function saved(\Closure $callback): void
    {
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
     * @param array<string, mixed> $attributes
     * @return TModel
     */
    public function create(array $attributes): Model
    {
        return new ($this->class)();
    }
}
