<?php

declare(strict_types=1);

namespace Checks;

use function strlen;
use function strrev;

final readonly class Luhn
{
    public static function sum(string $digits): int
    {
        $sum = 0;
        $reversed = strrev($digits);
        $length = strlen($reversed);
        for ($position = 0; $position < $length; $position++) {
            $digit = (int) $reversed[$position];
            if ($position % 2 === 1) {
                $digit = $digit >= 5 ? ($digit * 2) - 9 : $digit * 2;
            }
            $sum += $digit;
        }
        return $sum;
    }
}

echo Luhn::sum('8001015009087'), ' ', Luhn::sum('79927398713'), ' ', Luhn::sum(''), "\n";
echo strrev('12 3'), '|', strrev(''), '|', strrev('a'), '|', \strrev(strrev('round trip')), "\n";
$word = 'stressed';
echo strrev($word), ' ', strlen(strrev($word . '!')), "\n";
