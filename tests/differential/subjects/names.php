<?php

declare(strict_types=1);

namespace Names;

use DateTimeImmutable;

// The forms of StringManipulation 3.0.3 that sections 56 to 63 convert, written by hand for
// the harness: a string constant default, a private preg_replace wrapper with a pattern and
// with two lists, look-around without u, preg_split with u and its captures, a match after
// .=, named arguments of built-ins, min and max, and an immutable date read in UTC.
final readonly class Surname
{
    private const string BLANKS = " \t\n\r\0\x0B";

    public static function fix(?string $name): ?string
    {
        if ($name === null) {
            return null;
        }

        $name = self::clean($name);
        $name = self::replace('# {2,}#', ' ', $name);
        $name = implode('-', array_map(ucwords(...), explode('-', strtolower($name))));
        $name = self::replace(
            ['#\bV(?=(?:an|on)\b)#', '#\bD(?=(?:e[nrs]?|u)\b)#', '#\bL(?=[ae]\b)#'],
            ['v', 'd', 'l'],
            $name,
        );

        $parts = preg_split('#(?<!\p{L})((?:[Mm]a?c)+)(?! )([a-z]?)#u', $name, flags: PREG_SPLIT_DELIM_CAPTURE);
        if ($parts === false) {
            return $name;
        }

        $fixed = '';
        foreach ($parts as $index => $part) {
            $fixed .= match ($index % 3) {
                1 => str_replace('m', replace: 'M', subject: $part),
                2 => strtoupper($part),
                default => $part,
            };
        }

        return $fixed;
    }

    public static function clean(string $text, string $characters = self::BLANKS): string
    {
        return trim($text, $characters);
    }

    public static function isValidDate(string $date, string $format = 'Y-m-d H:i:s'): bool
    {
        $read = date_create_immutable_from_format("e\\#{$format}", "UTC#{$date}");

        if (!$read instanceof DateTimeImmutable || $read->format($format) !== $date) {
            return false;
        }

        /**
         * @var array{year: int, month: int, day: int, hour: int, minute: int, second: int} $parts
         */
        $parts = date_parse($read->format('Y-m-d H:i:s'));

        return checkdate($parts['month'], $parts['day'], $parts['year'])
            && min($parts['hour'], $parts['minute'], $parts['second']) >= 0
            && max($parts['hour'] - 23, $parts['minute'] - 59, $parts['second'] - 59) <= 0;
    }

    /**
     * @param list<non-empty-string>|non-empty-string $pattern
     * @param list<string>|string $replacement
     */
    private static function replace(array|string $pattern, array|string $replacement, string $subject): string
    {
        return preg_replace($pattern, $replacement, $subject) ?? $subject;
    }
}

function fix(string $name): string
{
    return Surname::fix($name) ?? '';
}

function fixMaybe(?string $name): ?string
{
    return Surname::fix($name);
}

function clean(string $text): string
{
    return Surname::clean($text);
}

function validDate(string $date, string $format): bool
{
    return Surname::isValidDate($date, $format);
}

function validDefault(string $date): bool
{
    return Surname::isValidDate($date);
}
