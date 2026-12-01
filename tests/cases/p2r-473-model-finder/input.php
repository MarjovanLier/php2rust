<?php

declare(strict_types=1);

namespace App;

use Illuminate\Database\Eloquent\Model;

// A finder converts into the model's impl, and its body by P2R-413.
final class City extends Model
{
    protected $fillable = ['name'];

    public $timestamps = false;

    public static function named(string $name): ?self
    {
        return self::query()->where('name', $name)->first();
    }

    public static function lastNamed(string $name): ?City
    {
        return static::query()->where('name', $name)->first();
    }
}

function nameOf(?City $city): string
{
    return $city === null ? 'none' : $city->name;
}

City::create(['name' => 'Veghel']);
echo nameOf(City::named('Veghel')), ' ', nameOf(City::named('Uden')), ' ', nameOf(City::lastNamed('Veghel')), "\n";
