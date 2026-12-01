<?php

declare(strict_types=1);

// A ?: with a null arm is nullable: a first assignment takes the other arm's type, and a
// string that may be null is copied out of the place it reads.
final readonly class Seo
{
    public function __construct(public ?string $published, public string $title)
    {
    }
}

function times(?Seo $seo): string
{
    $time = $seo instanceof Seo ? $seo->published : null;
    $title = $seo !== null ? $seo->title : null;
    $size = $seo === null ? null : 5;

    return ($time ?? 'none') . ' ' . ($title ?? 'none') . ' ' . ($size ?? 0);
}

function nullable(bool $c): ?string
{
    return $c ? 'a' : null;
}

// A parameter or a variable that may be null as the other arm.
function picked(bool $c, ?string $s): string
{
    $t = $c ? $s : null;
    $u = $s;
    $v = $c ? null : $u;

    return ($t ?? 'none') . ' ' . ($v ?? 'none');
}

echo times(new Seo('t', 'T')), ' | ', times(new Seo(null, 'T')), ' | ', times(null), "\n";
echo nullable(true) ?? 'null', nullable(false) ?? 'null', "\n";
echo picked(true, 'a'), ' | ', picked(false, 'a'), ' | ', picked(true, null), "\n";
