<?php

declare(strict_types=1);

namespace Ids\Support;

use function gettype;
use function is_scalar;

final readonly class Describe
{
    public static function value(mixed $value): string
    {
        if (is_scalar($value)) {
            return (string) $value;
        }

        return gettype($value);
    }
}
