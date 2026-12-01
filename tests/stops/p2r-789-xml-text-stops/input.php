<?php

declare(strict_types=1);

// Other flags, another encoding, or no flags stop.
function quoted(string $text): string
{
    return htmlspecialchars($text, ENT_QUOTES);
}

function latin(string $text): string
{
    return htmlspecialchars($text, ENT_XML1, 'ISO-8859-1');
}

function bare(string $text): string
{
    return htmlspecialchars($text);
}

function joined(string $text): string
{
    return htmlspecialchars($text, ENT_XML1 | ENT_QUOTES);
}
