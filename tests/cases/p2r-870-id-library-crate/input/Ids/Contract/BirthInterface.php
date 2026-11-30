<?php

declare(strict_types=1);

namespace Ids\Contract;

use ArrayAccess;
use Override;

/**
 * @extends ArrayAccess<string, string>
 */
interface BirthInterface extends ArrayAccess
{
    public string $year { get; }

    public string $month { get; }

    /** @return array{year: string, month: string} */
    public function parts(): array;

    #[Override]
    public function offsetGet(mixed $offset): string;
}
