<?php

declare(strict_types=1);

namespace Ids\Dto;

use Ids\Contract\BirthInterface;
use Ids\Contract\StatusInterface;
use Ids\Kind\Status;

final readonly class Card
{
    public bool $isLocal;

    public function __construct(
        public bool $valid,
        public ?BirthInterface $birth,
        public ?StatusInterface $status,
    ) {
        $this->isLocal = $status?->isLocal() === true;
    }

    public static function empty(): self
    {
        return new self(valid: false, birth: null, status: null);
    }

    public function isVisitor(): bool
    {
        return $this->valid && $this->status === Status::Visitor;
    }

    public function statusText(): ?string
    {
        return $this->status?->value;
    }
}
