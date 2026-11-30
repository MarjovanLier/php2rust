<?php

declare(strict_types=1);

namespace IdsProgram;

use Override;

use function ctype_digit;
use function strlen;
use function strrev;
use function substr;

// A program over the forms of SouthAfricanIDValidator 4.0.2 (sections 64 to 71), written by
// hand for the harness: it checks a batch of ID numbers and prints a line for each.
interface RaceInterface
{
    public function isLegacy(): bool;
}

enum Race: string implements RaceInterface
{
    case Legacy = 'legacy';
    case Modern = 'modern';

    public static function fromDigit(string $digit): ?self
    {
        if ($digit < '0' || $digit > '9') {
            return null;
        }

        return $digit >= '8' ? self::Modern : self::Legacy;
    }

    #[Override]
    public function isLegacy(): bool
    {
        return $this === self::Legacy;
    }
}

final readonly class Report
{
    public string $line;

    public function __construct(
        public string $digits,
        public ?RaceInterface $race,
    ) {
        $this->line = $digits . ($race?->isLegacy() === true ? ' legacy' : ' modern');
    }
}

final readonly class Checks
{
    private const array LENGTHS = ['13'];

    public static function luhn(string $digits): bool
    {
        if (!ctype_digit($digits)) {
            return false;
        }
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

        return $sum % 10 === 0;
    }

    public static function longEnough(string $digits): bool
    {
        foreach (self::LENGTHS as $length) {
            if ((string) strlen($digits) === $length) {
                return true;
            }
        }

        return false;
    }

    public static function report(string $digits): ?Report
    {
        if (!self::longEnough($digits) || !self::luhn($digits)) {
            return null;
        }

        return new Report($digits, Race::fromDigit(substr($digits, 11, 1)));
    }
}

$valid = 0;
foreach (['8001015009087', '8701105800085', '8001015009088', '123', '4806010046080', '8001015009004'] as $id) {
    $line = Checks::report($id)?->line;
    if ($line === null) {
        echo $id, " rejected\n";
        continue;
    }
    $valid++;
    echo $line, "\n";
}
echo 'valid ', $valid, "\n";
