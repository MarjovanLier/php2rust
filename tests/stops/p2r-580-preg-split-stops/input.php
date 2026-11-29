<?php

declare(strict_types=1);

function stops(string $s): void
{
    $a = preg_split('#a#', $s);
    $b = preg_split('#\w#u', $s);
    $c = preg_split('#[\d]#u', $s);
    $d = preg_split('#[[:alpha:]]#u', $s);
    $e = preg_split('#a#ui', $s);
    $f = preg_split('#a*#u', $s);
    $g = preg_split('#a#u', $s, 2);
    $h = preg_split('#a#u', $s, flags: PREG_SPLIT_NO_EMPTY);
    $i = preg_split('#(?<=\p{L}+)a#u', $s);
    if ($a !== false && $b !== false && $c !== false && $d !== false && $e !== false
        && $f !== false && $g !== false && $h !== false && $i !== false) {
        echo count($a) + count($b) + count($c) + count($d) + count($e) + count($f) + count($g)
            + count($h) + count($i), "\n";
    }
}

function php_preg_split(string $s): string
{
    return $s;
}
