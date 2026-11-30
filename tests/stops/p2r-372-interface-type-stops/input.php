<?php

declare(strict_types=1);

namespace App;

interface Shape
{
    public function area(): int;
}

final readonly class Square implements Shape
{
    public function __construct(public int $side)
    {
    }

    public function area(): int
    {
        return $this->side * $this->side;
    }
}

// The interface's one implementer gives these types (P2R-860).
function measured(Shape $shape): int
{
    return $shape->area();
}

function made(): Shape
{
    return new Square(2);
}

function tested(Square $square): bool
{
    return $square instanceof Shape;
}

function named(): string
{
    return Shape::class;
}
