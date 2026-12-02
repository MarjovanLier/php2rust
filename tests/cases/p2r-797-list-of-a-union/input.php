<?php

declare(strict_types=1);

/**
 * The page links of a window: a map of page numbers to URLs, or a separator.
 *
 * @param list<string|array<int, string>> $elements
 */
function links(array $elements, int $current): string
{
    $out = "";
    foreach ($elements as $element) {
        if (is_string($element)) {
            $out .= "[" . $element . "]";
        }
        if (is_array($element)) {
            foreach ($element as $page => $url) {
                if ($page == $current) {
                    $out .= "(" . $page . ")";
                } else {
                    $out .= $url . " ";
                }
            }
        }
    }
    return $out;
}

/** @param list<string|array<int, string>> $elements */
function maps(array $elements): int
{
    $count = 0;
    foreach ($elements as $element) {
        if (!is_array($element)) {
            continue;
        }
        $count += count($element);
    }
    return $count;
}

/** @param list<string|list<int>> $elements */
function lists(array $elements): string
{
    $out = "";
    foreach ($elements as $element) {
        $out .= is_array($element) ? "list " : "text ";
    }
    return $out;
}

/** @param array{year: int}|string $value */
function yearOf(array|string $value): int
{
    if (is_array($value)) {
        return $value['year'];
    }
    return 0;
}

echo links([[1 => "a", 2 => "b"], "...", [9 => "z", 10 => "y"]], 2), "\n";
echo links([["a", "b"], "..."], 1), "\n";
echo yearOf(['year' => 2026]), yearOf("x"), "\n";
echo links([], 1), "|\n";
echo maps([[1 => "a", 2 => "b"], "...", [9 => "z", 10 => "y"]]), "\n";
echo lists(["a", [1, 2], []]), "\n";
