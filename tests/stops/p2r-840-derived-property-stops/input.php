<?php

declare(strict_types=1);

final readonly class Twice
{
    public int $size;

    public function __construct(
        public string $name,
    ) {
        $this->size = 1;
        $this->size = 2;
    }
}

final readonly class Missing
{
    public int $size;

    public int $other;

    public function __construct(
        public string $name,
    ) {
        $this->size = 1;
    }
}

final readonly class ReadsThis
{
    public string $copy;

    public function __construct(
        public string $name,
    ) {
        $this->copy = $this->name;
        echo 'x';
    }
}

final readonly class Kinds
{
    public static int $count;

    public $untyped;

    public function __construct() {}
}

final readonly class NoProperty
{
    public function __construct(
        public string $name,
    ) {
        echo $name;
    }
}
