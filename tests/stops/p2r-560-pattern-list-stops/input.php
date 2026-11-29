<?php

declare(strict_types=1);

/**
 * @param list<non-empty-string> $patterns
 */
function stops(string $s, array $patterns): void
{
    echo preg_replace(['#a#', '#b#'], ['x'], $s) ?? '', "\n";
    echo preg_replace([], [], $s) ?? '', "\n";
    echo preg_replace([1 => '#a#'], [1 => 'x'], $s) ?? '', "\n";
    echo preg_replace(['#a#'], 'x', $s) ?? '', "\n";
    echo preg_replace('#a#', ['x'], $s) ?? '', "\n";
    echo preg_replace($patterns, ['x'], $s) ?? '', "\n";
    echo preg_replace(['#a*#', '#$x#'], ['y', 'z'], $s) ?? '', "\n";
    echo preg_replace(['#a#'], ['$1'], $s), "\n";
}
