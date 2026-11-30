<?php

declare(strict_types=1);

interface Lonely
{
    public function name(): string;
}

interface Shared
{
    public function size(): int;
}

final readonly class One implements Shared
{
    public function size(): int
    {
        return 1;
    }
}

final readonly class Two implements Shared
{
    public function size(): int
    {
        return 2;
    }
}

function first(Lonely $lonely): string
{
    return $lonely->name();
}

function second(Shared $shared): int
{
    return $shared->size();
}
