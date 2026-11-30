<?php

declare(strict_types=1);

function f(string $s, int $n, ?string $maybe): void
{
    echo strrev(), "\n";
    echo strrev($s, $s), "\n";
    echo strrev($n), "\n";
    echo strrev($maybe), "\n";
    echo strrev(text: $s), "\n";
    echo strrev(...[$s]), "\n";
}
