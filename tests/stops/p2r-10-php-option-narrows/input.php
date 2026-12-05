<?php

declare(strict_types=1);

// php.txt names 8.4 only, so the stop that only 8.4 gives prints without the version in
// front.
final readonly class Point
{
    public function __construct(final int $x)
    {
    }
}

echo new Point(1)->x, "\n";
