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

function uses(bool $wanted, string $text, ?string $given): string
{
    $length = strlen($wanted ? $text . '!' : 'x');
    $chosen = $given ?? ($wanted ? 'g' . $text : 'none');
    $same = ($wanted ? 'a' . $text : 'b') === 'ax' ? 'same' : 'other';
    return $length . ' ' . $chosen . ' ' . $same . ' ' . suffix(!$wanted, $text);
}

echo suffix(true, 'a=1'), ' ', suffix(false, 'a=1'), "\n";
echo uses(true, 'x', null), ' ', uses(false, 'x', 'set'), ' ', uses(true, 'y', 'set'), "\n";
echo prefix(true, 'x'), ' ', prefix(false, 'x'), "\n";
echo both(1, 'item'), ' ', both(3, 'item'), "\n";
