<?php

declare(strict_types=1);

function shown(?string $query): string
{
    return $query ? 'query ' . $query : 'none';
}

function label(?string $name): string
{
    return $name ? $name : 'anonymous';
}

function first(?string $value): ?string
{
    return $value;
}

function tested(?string $value): string
{
    $out = '';
    if (first($value)) {
        $out .= 'if ';
    }
    if (!first($value)) {
        $out .= 'not ';
    }
    if (first($value) && $value !== ' ') {
        $out .= 'and';
    }
    return $out;
}

foreach ([null, '', '0', '00', ' ', 'a=1'] as $value) {
    echo shown($value), '|', label($value), '|', tested($value), "\n";
}
