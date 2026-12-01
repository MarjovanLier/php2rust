<?php

declare(strict_types=1);

// A docblock that narrows a nullable property makes Mago type the read without null with no
// check, so the read keeps its nullable type and stops where a string is needed.
final readonly class Card
{
    /**
     * @param string $image
     */
    public function __construct(
        public ?string $image,
        /** @var string */
        public ?string $title,
    ) {
    }

    public function url(): string
    {
        return 'storage/' . $this->image;
    }

    public function heading(): string
    {
        return 'Title: ' . $this->title;
    }
}

echo (new Card('a', 'b'))->url(), (new Card('a', 'b'))->heading(), "\n";
