<?php

declare(strict_types=1);

final readonly class Lists
{
    public const NAMES = ['a', 'b'];

    public const MIXED = ['a', 'k' => 'b'];

    public const NUMBERS = ['a', 2];

    public static function first(): string
    {
        return self::NAMES[0];
    }

    /** @return list<string> */
    public static function all(): array
    {
        return self::NAMES;
    }
}
