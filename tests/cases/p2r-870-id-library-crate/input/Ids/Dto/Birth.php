<?php

declare(strict_types=1);

namespace Ids\Dto;

use BadMethodCallException;
use Ids\Contract\BirthInterface;
use Ids\Support\Describe;
use InvalidArgumentException;
use Override;

final readonly class Birth implements BirthInterface
{
    public function __construct(
        public string $year,
        public string $month,
    ) {}

    /** @return array{year: string, month: string} */
    #[Override]
    public function parts(): array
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
            default => throw new InvalidArgumentException('No part "' . Describe::value($offset) . '".'),
        };
    }

    #[Override]
    public function offsetSet(mixed $offset, mixed $value): void
    {
        throw new BadMethodCallException(
            'Cannot set "' . Describe::value($offset) . '" to "' . Describe::value($value) . '".',
        );
    }

    #[Override]
    public function offsetUnset(mixed $offset): void
    {
        throw new BadMethodCallException('Cannot unset "' . Describe::value($offset) . '".');
    }
}
