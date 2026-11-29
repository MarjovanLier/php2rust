<?php

declare(strict_types=1);

// A program over the forms of StringManipulation 3.0.3, written by hand for the harness:
// it fixes a list of surnames and checks a list of dates, and prints a summary.
final readonly class Register
{
    private const string BLANKS = " \t";

    public static function surname(string $name): string
    {
        $name = self::replace('# {2,}#', ' ', trim($name, self::BLANKS));
        $name = implode('-', array_map(ucwords(...), explode('-', strtolower($name))));
        $name = self::replace(['#\bV(?=(?:an|on)\b)#', '#\bD(?=(?:e[nrs]?|u)\b)#'], ['v', 'd'], $name);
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

    public static function date(string $date, string $format = 'Y-m-d'): bool
    {
        $read = date_create_immutable_from_format("e\\#{$format}", "UTC#{$date}");
        if (!$read instanceof DateTimeImmutable || $read->format($format) !== $date) {
            return false;
        }
        return true;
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

$fixed = 0;
foreach (['  mcdonald ', 'VAN  DER BERG', 'de la cruz', 'o\'macmillan-smith', 'Mac Donald'] as $name) {
    $done = Register::surname($name);
    if ($done !== $name) {
        $fixed++;
    }
    echo $done, "\n";
}
$valid = 0;
foreach (['2024-02-29', '2023-02-29', '2023-12-31', '2023-13-01'] as $date) {
    if (Register::date($date)) {
        $valid++;
    }
}
echo 'fixed ', $fixed, ', valid ', $valid, ', ', Register::date('3:04 pm', 'g:i a') ? 'clock' : 'no clock', "\n";
