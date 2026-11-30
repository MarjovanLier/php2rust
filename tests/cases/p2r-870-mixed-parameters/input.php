<?php

declare(strict_types=1);

namespace Values;

use ArrayAccess;
use BadMethodCallException;
use Override;

use function gettype;
use function is_scalar;

final readonly class Describer
{
    public static function describe(mixed $value): string
    {
        if (is_scalar($value)) {
            return (string) $value;
        }

        return gettype($value);
    }

    public static function kind(mixed $value): string
    {
        return gettype($value);
    }
}

/**
 * @implements ArrayAccess<string, bool|array{year: string}|string|null>
 */
final readonly class Record implements ArrayAccess
{
    public function __construct(
        public bool $valid,
    ) {}

    #[Override]
    public function offsetExists(mixed $offset): bool
    {
        return $offset === 'valid';
    }

    #[Override]
    public function offsetGet(mixed $offset): bool|array|string|null
    {
        return $offset === 'valid' ? $this->valid : null;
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
        throw new BadMethodCallException('Cannot unset "' . Describer::describe(value: $offset) . '".');
    }
}

/**
 * @param bool|array{year: string}|string|null $value
 */
function attempt(Record $record, bool|array|string|null $value): void
{
    try {
        $record->offsetSet('valid', $value);
    } catch (BadMethodCallException $exception) {
        echo $exception->getMessage(), "\n";
    }
}

$record = new Record(true);
attempt($record, true);
attempt($record, false);
attempt($record, 'text');
attempt($record, null);
/** @var array{year: string} $date */
$date = ['year' => '80'];
attempt($record, $date);
try {
    $record->offsetUnset('day');
} catch (BadMethodCallException $exception) {
    echo $exception->getMessage(), "\n";
}
echo Describer::kind(7), ' ', Describer::kind(value: -1), "\n";
