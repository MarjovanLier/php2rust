<?php

declare(strict_types=1);

enum Size: string
{
    case Small = 's';
    case Large = 'l';
}

function label(int $n, string $word, Size $size): string
{
    $out = '<';
    $out .= match ($n % 2) {
        0 => 'even',
        default => 'odd' . $n,
    };
    $out .= match ($word) {
        'a', 'b' => strtoupper($word),
        default => $word . $out,
    };
    $out .= match ($size) {
        Size::Small => '-',
        Size::Large => '+',
    };
    return $out . '>';
}

echo label(2, 'a', Size::Small), label(3, 'z', Size::Large), "\n";
