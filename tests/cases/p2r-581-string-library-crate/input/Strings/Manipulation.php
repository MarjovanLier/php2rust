<?php

declare(strict_types=1);

namespace Strings;

use DateTimeImmutable;

use function date_create_immutable_from_format;
use function max;
use function min;
use function preg_split;

// The library's shape in two files: a table class and a class with every form that
// sections 56 to 63 convert, written by hand.
final readonly class Manipulation
{
    private const string BLANKS = " \t\n\r\0\x0B";

    public static function removeAccents(string $text): string
    {
        return strtr($text, Accents::MAP);
    }

    public static function nameFix(?string $name): ?string
    {
        if ($name === null) {
            return null;
        }

        $name = self::trim(self::removeAccents($name));
        $name = self::regexReplace('# {2,}#', ' ', $name);
        $name = implode('-', array_map(ucwords(...), explode('-', strtolower($name))));
        $name = self::regexReplace(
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

        return self::isValidTimePart($parts);
    }

    public static function trim(string $text, string $characters = self::BLANKS): string
    {
        return trim($text, $characters);
    }

    /**
     * @param array{year: int, month: int, day: int, hour: int, minute: int, second: int} $parts
     */
    private static function isValidTimePart(array $parts): bool
    {
        $lowest = min($parts['hour'], $parts['minute'], $parts['second']);
        $overflow = max($parts['hour'] - 23, $parts['minute'] - 59, $parts['second'] - 59);

        return checkdate($parts['month'], $parts['day'], $parts['year']) && $lowest >= 0 && $overflow <= 0;
    }

    /**
     * @param list<non-empty-string>|non-empty-string $pattern
     * @param list<string>|string $replacement
     */
    private static function regexReplace(array|string $pattern, array|string $replacement, string $subject): string
    {
        return preg_replace($pattern, $replacement, $subject) ?? $subject;
    }
}
