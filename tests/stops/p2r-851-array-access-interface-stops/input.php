<?php

declare(strict_types=1);

interface Countable_ extends Countable
{
    public function size(): int;
}

/** @extends ArrayAccess<string, string> */
interface Lookup extends ArrayAccess
{
    #[Override]
    public function offsetExists(mixed $offset): bool;

    #[Override]
    public function first(): string;
}

enum Keyed: string implements Lookup
{
    case K = 'k';

    public function first(): string
    {
        return 'k';
    }
}
