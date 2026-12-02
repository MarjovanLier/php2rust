<?php

declare(strict_types=1);

final class Notice
{
    public const WARNING = 'We could not confirm the note. '
        . 'Please try again, or "write" to us instead.';

    private const NESTED = 'a' . "b\n" . 'c' . '';

    public static function both(): string
    {
        return self::WARNING . '|' . self::NESTED;
    }
}

echo Notice::WARNING, "\n";
echo Notice::both(), "\n";
