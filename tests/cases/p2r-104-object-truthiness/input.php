<?php

declare(strict_types=1);

// An object is always true in PHP, so `$v` of a class that may be null narrows as
// `$v !== null` does, and `!$v` as `$v === null` (P2R-104). A property of an object
// that is not null takes ?? (P2R-105).
final class Note
{
    public function __construct(
        public readonly ?string $text,
        public readonly string $title,
    ) {
    }
}

function show(?Note $note): string
{
    if ($note) {
        return $note->title . ':' . ($note->text ?? 'empty');
    }

    return 'none';
}

function first(?Note $note): string
{
    if (!$note) {
        return 'missing';
    }

    return $note->text ?? 'blank';
}

// In any other condition the value is only tested.
function either(?Note $a, ?Note $b): string
{
    return ($a || !$b) ? 'some' : 'none';
}

// isset() of a variable that is always set, maybe to null, is a null check.
function noted(?string $text): string
{
    if (isset($text)) {
        return $text;
    }

    return isset($text) ? 'set' : 'none';
}

// `$v instanceof C` of a value that may be null of class C is a null check.
function titled(?Note $note): string
{
    if ($note instanceof Note) {
        return $note->title;
    }

    return $note instanceof Note ? 'set' : 'none';
}

echo show(new Note('a', 'x')), ' ', show(new Note(null, 'y')), ' ', show(null), "\n";
echo titled(new Note('a', 'x')), ' ', titled(null), "\n";
echo noted('a'), ' ', noted(null), "\n";
echo either(null, null), ' ', either(null, new Note('c', 'd')), ' ', either(new Note('e', 'f'), null), "\n";
echo first(null), ' ', first(new Note('b', 'z')), ' ', first(new Note(null, 'z')), "\n";
