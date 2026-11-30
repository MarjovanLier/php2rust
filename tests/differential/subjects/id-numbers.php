<?php

declare(strict_types=1);

namespace Ids;

use ArrayAccess;
use BadMethodCallException;
use InvalidArgumentException;
use Override;

use function checkdate;
use function ctype_digit;
use function gettype;
use function is_scalar;
use function str_starts_with;
use function strlen;
use function strrev;
use function substr;

// The forms of SouthAfricanIDValidator 4.0.2 that sections 64 to 71 convert, written by
// hand for the harness: strrev, the ordering of strings, a list constant in a foreach,
// ?-> on a call and on an enum, a readonly property set in the constructor, a value typed
// by an interface, Override, ArrayAccess, and a mixed parameter typed by its calls. A
// property of an interface is PHP 8.4 syntax, which the PHP 8.3 run of the harness cannot
// read, so the case folders of section 69 cover it.
interface RaceInterface
{
    public function isLegacy(): bool;
}

enum Race: string implements RaceInterface
{
    case White = 'white';
    case Indian = 'indian';
    case Unspecified = 'unspecified';
    case Unknown = 'unknown';

    public static function fromDigit(string $digit): ?self
    {
        return match ($digit) {
            '0', '1', '2', '3' => self::White,
            '4', '5', '6', '7' => self::Indian,
            '8' => self::Unspecified,
            '9' => self::Unknown,
            default => null,
        };
    }

    #[Override]
    public function isLegacy(): bool
    {
        return match ($this) {
            self::Unspecified, self::Unknown => false,
            default => true,
        };
    }
}

enum Citizenship: string
{
    case Citizen = 'citizen';
    case Resident = 'resident';
    case Refugee = 'refugee';

    public static function fromDigit(string $digit): ?self
    {
        return match ($digit) {
            '0' => self::Citizen,
            '1' => self::Resident,
            '2' => self::Refugee,
            default => null,
        };
    }
}

final readonly class Describer
{
    public static function describe(mixed $value): string
    {
        if (is_scalar($value)) {
            return (string) $value;
        }

        return gettype($value);
    }
}

/**
 * @implements ArrayAccess<string, string>
 */
final readonly class Parts implements ArrayAccess
{
    public function __construct(
        public string $year,
        public string $month,
    ) {}

    #[Override]
    public function offsetExists(mixed $offset): bool
    {
        return $offset === 'year' || $offset === 'month';
    }

    #[Override]
    public function offsetGet(mixed $offset): string
    {
        return match ($offset) {
            'year' => $this->year,
            'month' => $this->month,
            default => throw new InvalidArgumentException('Invalid offset "' . Describer::describe($offset) . '".'),
        };
    }

    #[Override]
    public function offsetSet(mixed $offset, mixed $value): void
    {
        throw new BadMethodCallException(
            'Cannot set "' . Describer::describe($offset) . '" to "' . Describer::describe($value) . '".',
        );
    }

    #[Override]
    public function offsetUnset(mixed $offset): void
    {
        throw new BadMethodCallException('Cannot unset "' . Describer::describe($offset) . '".');
    }
}

final readonly class Luhn
{
    public static function isValid(string $number): bool
    {
        if (!ctype_digit($number)) {
            return false;
        }

        return (self::weightedSum($number, 1) % 10) === 0;
    }

    private static function weightedSum(string $digits, int $doubledRemainder): int
    {
        $sum = 0;
        $reversed = strrev($digits);
        $length = strlen($reversed);
        for ($position = 0; $position < $length; $position++) {
            $digit = (int) $reversed[$position];
            if (($position % 2) === $doubledRemainder) {
                $digit = $digit >= 5 ? ($digit * 2) - 9 : $digit * 2;
            }
            $sum += $digit;
        }

        return $sum;
    }
}

final readonly class Outcome
{
    public bool $isLegacy;

    public function __construct(
        public bool $valid,
        public ?RaceInterface $race,
    ) {
        $this->isLegacy = $race?->isLegacy() === true;
    }
}

final readonly class Number
{
    private const array CENTURIES = ['18', '19', '20'];

    private function __construct(
        private string $digits,
    ) {}

    public static function sanitise(string $input): string
    {
        $digits = '';
        $length = strlen($input);
        for ($position = 0; $position < $length; $position++) {
            $byte = $input[$position];
            if ($byte >= '0' && $byte <= '9') {
                $digits .= $byte;
            }
        }

        return $digits;
    }

    public static function fromInput(string $input): ?self
    {
        $digits = self::sanitise($input);

        return strlen($digits) === 13 ? new self($digits) : null;
    }

    public static function validDate(string $date): bool
    {
        foreach (self::CENTURIES as $century) {
            $year = (int) ($century . substr($date, 0, 2));
            if (checkdate((int) substr($date, 2, 2), (int) substr($date, 4, 2), $year)) {
                return true;
            }
        }

        return false;
    }

    public function validate(): ?bool
    {
        if ($this->citizenship() === null) {
            return null;
        }

        return self::validDate(substr($this->digits, 0, 6)) && Luhn::isValid($this->digits);
    }

    public function birth(): ?string
    {
        $date = substr($this->digits, 0, 6);
        if (!self::validDate($date)) {
            return null;
        }

        return $date;
    }

    public function citizenship(): ?Citizenship
    {
        return Citizenship::fromDigit($this->digits[10]);
    }

    public function race(): ?Race
    {
        return Race::fromDigit($this->digits[11]);
    }

    public function sharesFirstElevenDigitsWith(?self $other): bool
    {
        if ($other === null) {
            return false;
        }

        return str_starts_with($this->digits, substr($other->digits, 0, 11));
    }
}

function compare(string $a, string $b): string
{
    return ($a < $b ? '<' : '-') . ($a <= $b ? '<=' : '--') . ($a > $b ? '>' : '-') . ($a >= $b ? '>=' : '--');
}

function reverse(string $text): string
{
    return strrev($text);
}

function sanitise(string $input): string
{
    return Number::sanitise($input);
}

function validate(string $input): ?string
{
    $valid = Number::fromInput($input)?->validate();
    if ($valid === null) {
        return null;
    }
    if ($valid) {
        return 'valid';
    }

    return 'invalid';
}

function birth(string $input): ?string
{
    return Number::fromInput($input)?->birth();
}

function citizenship(string $input): ?string
{
    return Number::fromInput($input)?->citizenship()?->value;
}

function legacy(string $digit): bool
{
    return Race::fromDigit($digit)?->isLegacy() === true;
}

function outcome(string $digit): bool
{
    return (new Outcome(true, Race::fromDigit($digit)))->isLegacy;
}

function duplicates(string $first, string $second): bool
{
    return Number::fromInput($first)?->sharesFirstElevenDigitsWith(Number::fromInput($second)) === true;
}

function describeText(string $text): string
{
    return Describer::describe($text);
}

function describeNumber(int $number): string
{
    return Describer::describe($number);
}

function setPart(string $offset, string $value): string
{
    try {
        (new Parts('80', '01'))->offsetSet($offset, $value);
    } catch (BadMethodCallException $exception) {
        return $exception->getMessage();
    }

    return 'set';
}

function getPart(string $offset): string
{
    try {
        return (new Parts('80', '01'))->offsetGet($offset);
    } catch (InvalidArgumentException $exception) {
        return $exception->getMessage();
    }
}
