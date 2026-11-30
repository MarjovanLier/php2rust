<?php

declare(strict_types=1);

namespace Ids;

use Override;

interface CitizenshipInterface
{
    public string $value { get; }
}

interface LabelInterface
{
    public string $label { get; }

    public int $size { get; }

    public function shout(): string;
}

enum Citizenship: string implements CitizenshipInterface
{
    case Citizen = 'citizen';
    case Resident = 'resident';
}

final readonly class Label implements LabelInterface
{
    public int $size;

    public function __construct(
        public string $label,
    ) {
        $this->size = 1;
    }

    #[Override]
    public function shout(): string
    {
        return $this->label . '!';
    }
}
