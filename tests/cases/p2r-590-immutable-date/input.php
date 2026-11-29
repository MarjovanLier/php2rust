<?php

declare(strict_types=1);

final readonly class Dates
{
    public static function isValidDate(string $date, string $format = 'Y-m-d H:i:s'): bool
    {
        $dateTime = date_create_immutable_from_format("e\\#{$format}", "UTC#{$date}");

        if (!$dateTime instanceof DateTimeImmutable || $dateTime->format($format) !== $date) {
            return false;
        }

        /**
         * @var array{year: int, month: int, day: int, hour: int, minute: int, second: int} $dateParts
         */
        $dateParts = date_parse($dateTime->format('Y-m-d H:i:s'));

        return checkdate($dateParts['month'], $dateParts['day'], $dateParts['year'])
            && min($dateParts['hour'], $dateParts['minute'], $dateParts['second']) >= 0
            && max($dateParts['hour'] - 23, $dateParts['minute'] - 59, $dateParts['second'] - 59) <= 0;
    }

    public static function year(string $text): string
    {
        $date = date_create_immutable_from_format('!Y', $text);
        if ($date instanceof DateTimeImmutable) {
            return $date->format('Y');
        }
        return '-';
    }

    public static function show(string $date, string $format): string
    {
        return self::isValidDate($date, $format) ? 'y' : 'n';
    }
}

echo Dates::show('2023-09-06 12:30:00', 'Y-m-d H:i:s'), Dates::show('2012-02-28', 'Y-m-d'),
    Dates::show('2012-02-30 12:12:12', 'Y-m-d H:i:s'), Dates::show('06-09-2023', 'd-m-Y'),
    Dates::show('2023-09-06 12:30:00', 'Y-m-d'), Dates::show('2023-12-25 25:00:00', 'Y-m-d H:i:s'),
    Dates::show('2024-02-29', 'Y-m-d'), Dates::show('31/04/2024', 'd/m/Y'), Dates::show('', 'Y-m-d'),
    ' ', Dates::year('1999'), Dates::year('x'), "\n";
