<?php

declare(strict_types=1);

/** @param array{}|list{array{'name': string}, array{'name': string}} $crumbs */
function names(array $crumbs = []): string
{
    $text = '';
    foreach ($crumbs as $crumb) {
        $text .= $crumb['name'] . ';';
    }

    return $text;
}

echo '[', names(), '] [', names([['name' => 'a'], ['name' => 'b']]), "]\n";
