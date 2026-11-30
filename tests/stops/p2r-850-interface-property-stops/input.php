<?php

declare(strict_types=1);

interface Settable
{
    public string $name { get; set; }
}

interface Untyped
{
    public $name { get; }
}

interface Protected_
{
    protected string $name { get; }
}

interface Named
{
    public string $title { get; }
}

interface Titled
{
    public string $title { get; }
}

enum Kind: string implements Named
{
    case A = 'a';
}

final readonly class Book implements Titled
{
    public function __construct(
        public int $title,
    ) {}
}
