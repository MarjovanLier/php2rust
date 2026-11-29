<?php

declare(strict_types=1);

function f(string $s): void
{
    echo str_replace('a', subject: $s, replace: 'b'), "\n";
    echo substr($s, length: 2), "\n";
    echo trim(String: $s), "\n";
    echo trim(text: $s), "\n";
    echo min(4, values: 2), "\n";
    echo str_repeat(string: $s, 2), "\n";
    echo strlen(...[$s]), "\n";
    $date = DateTime::createFromFormat(format: 'Y', datetime: '2024');
    if ($date instanceof DateTime) {
        echo $date->format(format: 'Y'), "\n";
    }
}
