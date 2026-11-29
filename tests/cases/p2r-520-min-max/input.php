<?php

declare(strict_types=1);

namespace Dates;

use function max;
use function min;

final class Clock
{
    public static function valid(int $hour, int $minute, int $second): bool
    {
        $lowest = min($hour, $minute, $second);
        $overflow = max($hour - 23, $minute - 59, $second - 59);
        return $lowest >= 0 && $overflow <= 0;
    }
}

function show(bool $ok): string
{
    return $ok ? 'y' : 'n';
}

echo show(Clock::valid(0, 0, 0)), show(Clock::valid(23, 59, 59)), show(Clock::valid(24, 0, 0)),
    show(Clock::valid(12, -1, 0)), show(Clock::valid(12, 30, 60)), "\n";
echo min(3, -2, 5), ' ', max(3, -2, 5), ' ', min(7, 7), ' ', max(-1, -8), "\n";
echo max(-9223372036854775807, 9223372036854775807), ' ', min(-9223372036854775807, 9223372036854775807), "\n";
$n = 4;
echo \min($n, 2) * 10, ' ', -max($n, 9), ' ', max(min($n, 3), 1), ' ', min(-5, $n), "\n";
