<?php

declare(strict_types=1);

final class Names
{
    private const string SPACES = '# {2,}#';

    public static function particles(string $name): string
    {
        return preg_replace(
            ['#\bV(?=(?:an|on)\b)#', '#\bD(?=(?:e[nrs]?|u)\b)#', '#\bL(?=[ae]\b)#'],
            ['v', 'd', 'l'],
            $name,
        ) ?? '';
    }

    public static function chain(string $text): string
    {
        return preg_replace(['#a#', '#b#', self::SPACES], ['b', 'c', ' '], $text) ?? '';
    }
}

foreach (['Van Der Berg', 'De La Cruz', 'Le  Roux', 'Vanessa Du Toit'] as $name) {
    echo '[', Names::particles($name), '] [', Names::chain($name), "]\n";
}
echo '[', Names::chain('ab  ba'), '] [', preg_replace(['#x#'], ['y'], 'xx') ?? '', "]\n";
