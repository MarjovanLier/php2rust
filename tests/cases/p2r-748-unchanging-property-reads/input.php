<?php

declare(strict_types=1);

// A property of a readonly class keeps the value its check found, so a read that Mago
// narrows to the type without null is that value.
final readonly class Card
{
    public function __construct(public ?string $image, public ?int $width)
    {
    }

    public function url(): string
    {
        if ($this->image === null) {
            return 'default';
        }

        if (str_starts_with($this->image, 'http')) {
            return $this->image;
        }

        return 'storage/' . $this->image;
    }

    public function width(): int
    {
        return $this->width !== null ? $this->width * 2 : 0;
    }
}

function alt(?Card $card): string
{
    if ($card !== null && $card->image !== null) {
        return $card->image;
    }

    return 'none';
}

$a = new Card(null, null);
$b = new Card('http://x', 3);
$c = new Card('y', 4);
echo $a->url(), ' ', $b->url(), ' ', $c->url(), ' ', $a->width(), $b->width(), ' ', alt($b), alt(null), "\n";
