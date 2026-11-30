<?php

declare(strict_types=1);

namespace Ids\Support;

use function ctype_digit;
use function strlen;
use function strrev;

final readonly class Checksum
{
    private const array YEARS = ['19', '20'];

    public static function digits(string $input): string
    {
        $kept = '';
        $length = strlen($input);
        for ($at = 0; $at < $length; $at++) {
            $byte = $input[$at];
            if ($byte >= '0' && $byte <= '9') {
                $kept .= $byte;
            }
        }

        return $kept;
    }

    public static function centuryOf(string $year): ?string
    {
        foreach (self::YEARS as $century) {
            if ($century . $year >= '1900') {
                return $century;
            }
        }

        return null;
    }

    public static function passes(string $number): bool
    {
        if (!ctype_digit($number)) {
            return false;
        }
        $sum = 0;
        $reversed = strrev($number);
        $length = strlen($reversed);
        for ($at = 0; $at < $length; $at++) {
            $digit = (int) $reversed[$at];
            if ($at % 2 === 1) {
                $digit = $digit >= 5 ? ($digit * 2) - 9 : $digit * 2;
            }
            $sum += $digit;
        }

        return $sum % 10 === 0;
    }
}
