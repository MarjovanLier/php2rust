<?php

declare(strict_types=1);

// A call arm of ?: is owned, and the other arm is copied to match it.
final readonly class Seo
{
    public function __construct(public string $title)
    {
    }

    public function full(): string
    {
        return $this->title . ' - Site';
    }
}

function heading(?Seo $seo, string $title): string
{
    return $seo instanceof Seo ? $seo->full() : $title;
}

function louder(bool $loud, string $text): string
{
    $shown = $loud ? strtoupper($text) : $text;

    return $shown;
}

function trimmed(bool $tidy, string $text): string
{
    return $tidy ? trim($text, ' ') : 'kept';
}

echo heading(new Seo('A'), 'B'), ' ', heading(null, 'B'), ' ';
echo louder(true, 'x'), louder(false, 'y'), ' ';
echo trimmed(true, ' t '), trimmed(false, ' t '), "\n";
