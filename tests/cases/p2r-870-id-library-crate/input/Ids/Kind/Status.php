<?php

declare(strict_types=1);

namespace Ids\Kind;

use Ids\Contract\StatusInterface;
use Override;

enum Status: string implements StatusInterface
{
    case Local = 'local';
    case Visitor = 'visitor';

    public static function fromDigit(string $digit): ?self
    {
        return match ($digit) {
            '0' => self::Local,
            '1' => self::Visitor,
            default => null,
        };
    }

    #[Override]
    public function isLocal(): bool
    {
        return $this === self::Local;
    }
}
