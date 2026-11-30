<?php

declare(strict_types=1);

namespace Ids;

use Ids\Dto\Birth;
use Ids\Dto\Card;
use Ids\Kind\Status;
use Ids\Support\Checksum;

use function strlen;
use function substr;

final readonly class Reader
{
    private function __construct(
        private string $digits,
    ) {}

    public static function of(string $input): ?self
    {
        $digits = Checksum::digits($input);
        if (strlen($digits) !== 9) {
            return null;
        }

        return new self($digits);
    }

    public function birth(): ?Birth
    {
        $year = substr($this->digits, 0, 2);
        if (Checksum::centuryOf($year) === null) {
            return null;
        }

        return new Birth($year, substr($this->digits, 2, 2));
    }

    public function status(): ?Status
    {
        return Status::fromDigit($this->digits[4]);
    }

    public static function card(string $input): Card
    {
        $reader = self::of($input);
        if ($reader === null || !Checksum::passes($reader->digits)) {
            return Card::empty();
        }

        return new Card(valid: true, birth: $reader->birth(), status: $reader->status());
    }

    /** @return array{year: string, month: string}|null */
    public static function parts(string $input): ?array
    {
        return self::of($input)?->birth()?->parts();
    }

    public static function statusOf(string $input): ?string
    {
        return self::of($input)?->status()?->value;
    }
}
