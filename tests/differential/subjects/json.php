<?php

declare(strict_types=1);

namespace Json;

// One text in a document under each flag set that P2R-890 converts.
function plain(string $text): string
{
    return (string) json_encode([$text]);
}

function slashes(string $text): string
{
    return (string) json_encode([$text], JSON_UNESCAPED_SLASHES);
}

function unicode(string $text): string
{
    return (string) json_encode(['text' => $text], JSON_UNESCAPED_UNICODE);
}

function pretty(string $text): string
{
    return (string) json_encode(
        ['text' => $text, 'list' => [$text, []]],
        JSON_UNESCAPED_SLASHES | JSON_PRETTY_PRINT | JSON_UNESCAPED_UNICODE,
    );
}
