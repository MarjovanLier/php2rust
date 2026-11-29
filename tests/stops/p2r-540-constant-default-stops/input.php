<?php

declare(strict_types=1);

class Limits
{
    public const int MAX = 3;

    public const string JOINED = 'a' . 'b';

    public static function capped(int $n = self::MAX): int
    {
        return $n;
    }

    public static function joined(string $s = self::JOINED): string
    {
        return $s;
    }

    public static function late(string $s = static::JOINED): string
    {
        return $s;
    }

    public static function outside(int $n = PHP_INT_SIZE): int
    {
        return $n;
    }
}
