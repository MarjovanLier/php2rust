<?php

declare(strict_types=1);

namespace Results;

use Override;

interface GenderInterface
{
    public function label(): string;
}

interface RaceInterface
{
    public function isLegacy(): bool;
}

interface DateInterface
{
    public function text(): string;
}

enum Gender: string implements GenderInterface
{
    case Female = 'female';
    case Male = 'male';

    #[Override]
    public function label(): string
    {
        return $this === self::Male ? 'M' : 'F';
    }
}

enum Race: string implements RaceInterface
{
    case Old = 'old';
    case New = 'new';

    #[Override]
    public function isLegacy(): bool
    {
        return $this === self::Old;
    }
}

final readonly class Date implements DateInterface
{
    public function __construct(
        public string $year,
    ) {}

    #[Override]
    public function text(): string
    {
        return '19' . $this->year;
    }
}

final readonly class Outcome
{
    public bool $isLegacy;

    public function __construct(
        public bool $valid,
        public ?GenderInterface $gender,
        public ?RaceInterface $race,
        public ?DateInterface $date,
    ) {
        $this->isLegacy = $race?->isLegacy() === true;
    }

    public function isMale(): bool
    {
        return $this->valid && $this->gender === Gender::Male;
    }

    public function describe(): string
    {
        $label = $this->gender?->label();
        $date = $this->date?->text();
        return ($label ?? '-') . ' ' . ($date ?? '-') . ' ' . ($this->isLegacy ? 'legacy' : 'modern');
    }
}

function pick(GenderInterface $gender): string
{
    return $gender->label();
}

function show(bool $value): string
{
    return $value ? 'y' : 'n';
}

$full = new Outcome(true, Gender::Male, Race::Old, new Date('80'));
$empty = new Outcome(false, null, null, null);
echo $full->describe(), ' ', show($full->isMale()), "\n";
echo $empty->describe(), ' ', show($empty->isMale()), "\n";
echo pick(Gender::Female), "\n";
