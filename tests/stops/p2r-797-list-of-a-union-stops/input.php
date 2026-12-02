<?php

declare(strict_types=1);

/** @param list<float|string> $elements */
function count_all(array $elements): int
{
    return count($elements);
}

/** @param string|list<int>|array<string, int> $value */
function shape(string|array $value): string
{
    return is_array($value) ? "array" : "text";
}

/** @return array{year: int}|array<string, string>|string */
function either(): array|string
{
    // The shape and the map could both take the literal.
    return ['year' => 2026];
}

// PHP keeps the int in the list, where is_float() is false.
echo count_all(["a", 1]), shape("a"), "\n";
echo is_string(either()) ? "text" : "array", "\n";

/** @param array{year: int}|array<string, string>|string $value */
function kind(array|string $value): string
{
    // A shape value is a PHP array too, so is_array() has two members to match.
    return is_array($value) ? "array" : "text";
}

echo kind("a"), "\n";
