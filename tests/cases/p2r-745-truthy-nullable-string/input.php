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

foreach ([null, '', '0', '00', ' ', 'a=1'] as $value) {
    echo shown($value), '|', label($value), "\n";
}
