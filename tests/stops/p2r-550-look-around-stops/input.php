<?php

declare(strict_types=1);

function stops(string $s): void
{
    echo preg_replace('#x(?=a(?=b))#', 'y', $s) ?? '', "\n";
    echo preg_replace('#(?<=a|bc)x#', 'y', $s) ?? '', "\n";
    echo preg_replace('#(?<=a+)x#', 'y', $s) ?? '', "\n";
    echo preg_replace('#(?=a)#', 'y', $s) ?? '', "\n";
    echo preg_replace('#x(?=a)*#', 'y', $s) ?? '', "\n";
    echo preg_replace('#x(?=a)#u', 'y', $s) ?? '', "\n";
    echo preg_replace_callback('#x(?=a)#', static fn(array $m): string => 'y', $s) ?? '', "\n";
    echo preg_match('#x(?=a)#', $s) === 1 ? 'y' : 'n', "\n";
}
