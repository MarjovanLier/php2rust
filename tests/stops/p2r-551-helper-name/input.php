<?php

declare(strict_types=1);

function php_preg_replace_around(string $s): string
{
    return preg_replace('#a(?=b)#', 'c', $s) ?? '';
}
