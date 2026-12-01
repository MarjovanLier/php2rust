<?php

declare(strict_types=1);

// A null check in the && chain of a ?: binds the value for the rest of the chain and the
// first arm, or tests it where nothing reads the value.
final readonly class Card
{
    public function __construct(public ?string $alt, public int $width)
    {
    }
}

function alt(?Card $card): string
{
    return $card instanceof Card && $card->alt ? $card->alt : 'none';
}

function wide(?Card $card): int
{
    return $card !== null && $card->width > 10 ? $card->width : 0;
}

function known(?Card $card, bool $flag): string
{
    return $card !== null && $flag ? 'yes' : 'no';
}

echo alt(new Card('a', 1)), alt(new Card('0', 1)), alt(new Card(null, 1)), alt(null), ' ';
echo wide(new Card(null, 20)), wide(new Card(null, 5)), wide(null), ' ';
echo known(null, true), known(new Card(null, 1), true), known(new Card(null, 1), false), "\n";
