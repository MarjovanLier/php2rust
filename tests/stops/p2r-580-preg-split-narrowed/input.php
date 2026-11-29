<?php

declare(strict_types=1);

function counted(string $s): int
{
    $parts = preg_split('#a#u', $s);
    if ($parts === false) {
        return $parts === false ? -1 : -2;
    }
    return count($parts);
}
