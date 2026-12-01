<?php

declare(strict_types=1);

// A document of lists, maps of string keys and scalar leaves, as json_encode() writes it.
function document(string $name, int $count, ?string $maybe, bool $flag): string
{
    $encoded = json_encode([
        '@context' => 'https://schema.org',
        'name' => $name,
        'count' => $count,
        'maybe' => $maybe,
        'flags' => [true, $flag, null],
        'nested' => ['a' => ['b' => 'c'], 'list' => ['x', 'y']],
        'empty' => [],
        '01' => 'a key PHP keeps as a string',
    ], JSON_UNESCAPED_SLASHES | JSON_PRETTY_PRINT);

    return (string) $encoded;
}

function plain(string $text): string
{
    return (string) json_encode([$text]);
}

function unicode(string $text): string
{
    return (string) json_encode([$text], JSON_UNESCAPED_UNICODE);
}

function zero(string $text): string
{
    return (string) json_encode(['text' => $text, 'none' => []], 0);
}

echo document('Ex', 3, null, false), "\n", document('Y', -7, 'm', true), "\n";
echo plain("q\"u\\o/\u{e9}\u{1f600}\x01\x7f\u{2028}\t\x08\x0c\r\n"), "\n";
echo unicode("\u{e9}/\u{2029}\u{2028}\u{1f600}"), "\n", zero('a/b'), "\n";
