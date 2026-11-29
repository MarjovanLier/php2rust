<?php

declare(strict_types=1);

function stops(int $n, ?string $maybe): string
{
    $out = '';
    $out .= match ($n) {
        1 => 'one',
        default => $n,
    };
    $maybe .= match ($n) {
        1 => 'one',
        default => 'more',
    };
    $total = 0;
    $total += match ($n) {
        1 => 1,
        default => 2,
    };
    return $out . $maybe . $total;
}
