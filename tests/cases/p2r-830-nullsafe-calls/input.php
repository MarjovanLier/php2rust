<?php

declare(strict_types=1);

namespace Ids;

use function str_starts_with;
use function strlen;
use function substr;

enum Race: string
{
    case Old = 'old';
    case New = 'new';

    public static function fromDigit(string $digit): ?self
    {
        return match ($digit) {
            '0', '1' => self::Old,
            '8' => self::New,
            default => null,
        };
    }

    public function isLegacy(): bool
    {
        return $this === self::Old;
    }
}

final readonly class Birth
{
    public function __construct(
        public string $year,
        public string $month,
    ) {}

    public function label(): string
    {
        return $this->year . '/' . $this->month;
    }
}

final readonly class Number
{
    private function __construct(
        private string $digits,
    ) {}

    public static function fromInput(string $input): ?self
    {
        return strlen($input) === 6 ? new self($input) : null;
    }

    public function birth(): ?Birth
    {
        $month = substr($this->digits, 2, 2);
        return $month === '00' ? null : new Birth(substr($this->digits, 0, 2), $month);
    }

    public function race(): ?Race
    {
        return Race::fromDigit(substr($this->digits, 5, 1));
    }

    public function sharesStartWith(?self $other, string $note): bool
    {
        echo $note;
        if ($other === null) {
            return false;
        }
        return str_starts_with($this->digits, substr($other->digits, 0, 4));
    }
}

function mark(string $text): string
{
    echo '[', $text, ']';
    return $text;
}

function show(?string $value): string
{
    return $value ?? 'null';
}

function legacy(string $digit, ?Race $race): string
{
    $fromCall = Race::fromDigit($digit)?->isLegacy() === true ? 'y' : 'n';
    $fromParameter = $race?->isLegacy() === true ? 'y' : 'n';
    return $fromCall . $fromParameter;
}

foreach (['800100', '800008', '80010', '801208'] as $input) {
    echo show(Number::fromInput($input)?->birth()?->label()), ' ',
        show(Number::fromInput($input)?->race()?->value), ' ',
        show(Number::fromInput($input)?->birth()?->year), "\n";
}
echo legacy('0', Race::New), legacy('8', null), legacy('x', Race::Old), "\n";
$same = Number::fromInput('800101')?->sharesStartWith(Number::fromInput('800199'), mark('a')) === true;
$missing = Number::fromInput('8001')?->sharesStartWith(Number::fromInput('800199'), mark('b')) === true;
$other = Number::fromInput('800101')?->sharesStartWith(Number::fromInput('8001'), mark('c')) === true;
echo "\n", $same ? 'y' : 'n', $missing ? 'y' : 'n', $other ? 'y' : 'n', "\n";
