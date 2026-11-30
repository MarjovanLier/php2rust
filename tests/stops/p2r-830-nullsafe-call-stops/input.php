<?php

declare(strict_types=1);

final class Failure extends Exception {}

final readonly class Box
{
    public function __construct(
        public string $text,
    ) {}

    public static function make(string $text): ?self
    {
        return $text === '' ? null : new self($text);
    }

    public function same(): self
    {
        return $this;
    }

    public function with(string $more): string
    {
        return $this->text . $more;
    }

    /** @throws Failure */
    public static function risky(string $text): string
    {
        if ($text === '') {
            throw new Failure('empty');
        }
        return $text;
    }
}

/** @throws Failure */
function f(string $s): void
{
    echo Box::make($s)?->with(Box::risky($s)) ?? '', "\n";
    echo Box::make($s)?->same()->with('x') === 'x' ? 'y' : 'n', "\n";
}
