<?php

declare(strict_types=1);

namespace Ids\Contract;

interface StatusInterface
{
    public string $value { get; }

    public function isLocal(): bool;
}
