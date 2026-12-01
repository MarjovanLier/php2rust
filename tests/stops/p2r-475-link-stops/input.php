<?php

declare(strict_types=1);

namespace App;

use Illuminate\Database\Eloquent\Model;
use Illuminate\Support\Carbon;

// A null link of a field that cannot be null, an operator outside the four, a value other
// than now(), and an operator on a field that is no date all stop.
/**
 * @property Carbon|null $founded_at
 */
final class City extends Model
{
    protected $casts = ['founded_at' => 'datetime'];

    public $timestamps = false;
}

function named(): ?City
{
    return City::query()->whereNotNull('name')->first();
}

function changed(): ?City
{
    return City::query()->where('founded_at', '<>', now())->first();
}

function dated(string $day): ?City
{
    return City::query()->where('founded_at', '<=', $day)->first();
}

function founded(): ?City
{
    return City::query()->where('founded_at', '<=', now())->first();
}

function regional(): ?City
{
    return City::query()->where('region', '<=', now())->first();
}
