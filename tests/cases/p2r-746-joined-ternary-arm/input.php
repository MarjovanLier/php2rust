<?php

declare(strict_types=1);

function suffix(bool $wanted, string $text): string
{
    return 'start' . ($wanted ? '?' . $text : '') . 'end';
}

function prefix(bool $wanted, string $text): string
{
    $joined = $wanted ? $text : "<{$text}>";
    return $joined . '|' . strlen($joined);
}

function both(int $count, string $text): string
{
    return $count > 1 ? $count . ' ' . $text . 's' : $count . ' ' . $text;
}

echo suffix(true, 'a=1'), ' ', suffix(false, 'a=1'), "\n";
echo prefix(true, 'x'), ' ', prefix(false, 'x'), "\n";
echo both(1, 'item'), ' ', both(3, 'item'), "\n";
