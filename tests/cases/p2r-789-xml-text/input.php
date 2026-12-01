<?php

declare(strict_types=1);

// htmlspecialchars with ENT_XML1 writes &, < and > as entities and leaves both quotes;
// PHP_EOL is a newline.
function line(string $text): string
{
    return '<loc>' . htmlspecialchars($text, ENT_XML1, encoding: 'UTF-8') . '</loc>' . PHP_EOL;
}

function plain(string $text): string
{
    return htmlspecialchars($text, ENT_XML1, 'UTF-8') . htmlspecialchars($text, \ENT_XML1) . \PHP_EOL;
}

foreach (['a&b', '<x>', '"q"', "it's", '&amp;', "\u{e9}", ''] as $text) {
    echo line($text);
    echo plain($text);
}
