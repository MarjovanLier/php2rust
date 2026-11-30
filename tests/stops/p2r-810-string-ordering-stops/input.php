<?php

declare(strict_types=1);

function f(string $s, int $n, ?string $maybe): void
{
    echo $s < $n ? 'y' : 'n', "\n";
    echo $maybe >= 'a' ? 'y' : 'n', "\n";
    echo $s == 'a' ? 'y' : 'n', "\n";
    echo $s <=> 'a', "\n";
}
