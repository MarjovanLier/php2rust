<?php

declare(strict_types=1);

final readonly class Codes
{
    private const NAMES = ['a', 'b'];

    public static function known(int $code): bool
    {
        return in_array($code, self::NAMES, true);
    }

    public static function loose(string $name): bool
    {
        return in_array($name, self::NAMES);
    }
}
