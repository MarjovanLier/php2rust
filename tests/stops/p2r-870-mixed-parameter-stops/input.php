<?php

declare(strict_types=1);

final readonly class Tools
{
    public static function unused(mixed $value): string
    {
        return is_scalar($value) ? (string) $value : 'other';
    }

    public static function spread(mixed $value): string
    {
        return is_scalar($value) ? (string) $value : 'other';
    }

    public static function passed(mixed $value): string
    {
        return is_scalar($value) ? (string) $value : 'other';
    }

    public static function forward(mixed $value): string
    {
        return self::passed($value);
    }
}

echo Tools::spread(...['a']), "\n";
echo Tools::forward('b'), "\n";
