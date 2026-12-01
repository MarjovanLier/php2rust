<?php

declare(strict_types=1);

// Each document misses one condition of P2R-890.
function floats(): string
{
    return (string) json_encode(['a' => 1.5]);
}

function intKey(): string
{
    return (string) json_encode(['0' => 'a']);
}

function mixedKinds(): string
{
    return (string) json_encode(['a' => 1, 2]);
}

function otherFlag(): string
{
    return (string) json_encode(['a'], JSON_HEX_TAG);
}

/** @param list<string> $names */
function notLiteral(array $names): string
{
    return (string) json_encode($names);
}

echo floats(), intKey(), mixedKinds(), otherFlag(), notLiteral(['a']), "\n";
