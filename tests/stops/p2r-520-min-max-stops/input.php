<?php

declare(strict_types=1);

function f(int $a, float $x, ?int $maybe, int|string $either): void
{
    echo min([1, 2]), "\n";
    echo max($a, $x), "\n";
    echo min($a, $maybe), "\n";
    echo max($either, $a), "\n";
    echo min(value: $a, values: 2), "\n";
    echo max(...[1, 2]), "\n";
    echo min(1.5, 2.5), "\n";
}
