<?php

declare(strict_types=1);

namespace App;

use Illuminate\Database\Eloquent\Builder;
use Illuminate\Database\Eloquent\Model;

// A local scope is left out of the output; a lowered controller inlines its calls.
final class City extends Model
{
    protected $fillable = ['name'];

    public $timestamps = false;

    /**
     * @param Builder<City> $query
     * @return Builder<City>
     */
    public function scopeNamed(Builder $query): Builder
    {
        return $query->whereNotNull('name')->where('name', '<>', 'Uden');
    }

    /**
     * @param Builder<City> $query
     * @return Builder<City>
     */
    public function scopeUnnamed(Builder $query): Builder
    {
        return $query->whereNull('name');
    }

    public static function named(string $name): ?self
    {
        return self::query()->where('name', $name)->first();
    }
}

function nameOf(?City $city): string
{
    return $city === null ? 'none' : $city->name;
}

City::create(['name' => 'Veghel']);
echo nameOf(City::named('Veghel')), ' ', nameOf(City::named('Uden')), "\n";
