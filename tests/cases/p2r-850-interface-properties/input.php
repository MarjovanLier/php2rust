<?php

declare(strict_types=1);

namespace Ids;

use ArrayAccess;
use BadMethodCallException;
use InvalidArgumentException;
use Override;

interface GenderInterface
{
    public string $value { get; }
}

interface RankInterface
{
    public int $value { get; }

    public string $name { get; }

    public function isHigh(): bool;
}

/**
 * @extends ArrayAccess<string, string>
 */
interface PartsInterface extends ArrayAccess
{
    public string $year { get; }

    public string $month { get; }

    /** @return array{year: string, month: string} */
    public function toArray(): array;

    #[Override]
    public function offsetGet(mixed $offset): string;
}

enum Gender: string implements GenderInterface
{
    case Female = 'female';
    case Male = 'male';
}

enum Rank: int implements RankInterface
{
    case Low = 1;
    case High = 9;

    #[Override]
    public function isHigh(): bool
    {
        return $this === self::High;
    }
}

final readonly class Parts implements PartsInterface
{
    public function __construct(
        public string $year,
        public string $month,
    ) {}

    /** @return array{year: string, month: string} */
    #[Override]
    public function toArray(): array
    {
        return ['year' => $this->year, 'month' => $this->month];
    }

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
            default => throw new InvalidArgumentException('Invalid offset "' . $offset . '".'),
        };
    }

    #[Override]
    public function offsetSet(mixed $offset, mixed $value): void
    {
        throw new BadMethodCallException('Cannot set "' . $offset . '" to "' . $value . '".');
    }

    #[Override]
    public function offsetUnset(mixed $offset): void
    {
        throw new BadMethodCallException('Cannot unset "' . $offset . '".');
    }
}

function show(bool $value): string
{
    return $value ? 'y' : 'n';
}

$parts = new Parts('80', '01');
echo Gender::Male->value, ' ', Rank::High->value, ' ', Rank::Low->name, ' ', show(Rank::High->isHigh()),
    show(Rank::Low->isHigh()), "\n";
echo $parts->year, $parts->month, ' ', $parts->toArray()['month'], ' ', $parts->offsetGet('year'), ' ',
    show($parts->offsetExists('day')), "\n";
try {
    $parts->offsetSet('year', '99');
} catch (BadMethodCallException $exception) {
    echo $exception->getMessage(), "\n";
}
