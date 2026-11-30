<?php

declare(strict_types=1);

namespace Results;

use function strlen;
use function strtoupper;

enum Race: string
{
    case Old = 'old';
    case New = 'new';

    public function isLegacy(): bool
    {
        return $this === self::Old;
    }
}

final readonly class Check
{
    public bool $isLegacy;

    public int $size;

    public readonly string $label;

    public ?string $shout;

    public function __construct(
        public bool $valid,
        public string $name,
        public ?Race $race,
    ) {
        $this->label = $name . ($valid ? '+' : '-');
        $this->isLegacy = $race?->isLegacy() === true;
        $this->size = strlen($name);
        $this->shout = $race?->value;
    }

    public static function invalid(): self
    {
        return new self(valid: false, name: '', race: null);
    }

    public function describe(): string
    {
        $shout = $this->shout;
        return $this->label . ' ' . $this->size . ' ' . ($this->isLegacy ? 'legacy' : 'modern') . ' '
            . ($shout ?? 'none') . ' ' . strtoupper($this->name);
    }
}

echo (new Check(true, 'ab', Race::Old))->describe(), "\n";
echo (new Check(false, 'xyz', Race::New))->describe(), "\n";
echo Check::invalid()->describe(), "\n";
$result = new Check(true, 'q', null);
echo $result->isLegacy ? 'y' : 'n', $result->size, $result->label, "\n";
