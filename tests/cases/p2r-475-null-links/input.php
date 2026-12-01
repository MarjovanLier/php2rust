<?php

declare(strict_types=1);

namespace App;

use Illuminate\Database\Eloquent\Model;

// whereNull and whereNotNull of a nullable field are conditions of the store's closure, in
// source order.
final class City extends Model
{
    protected $fillable = ['name', 'region'];

    public $timestamps = false;
}

function regionOf(?City $city): string
{
    if ($city === null) {
        return 'none';
    }
    return $city->region ?? 'no region';
}

City::create(['name' => 'Veghel', 'region' => null]);
City::create(['name' => 'Uden', 'region' => 'Maashorst']);
City::create(['name' => 'Veghel', 'region' => 'Meierijstad']);
echo regionOf(City::query()->whereNotNull('region')->where('name', 'Veghel')->first()), "\n";
echo regionOf(City::query()->where('name', 'Veghel')->whereNull('region')->first()), "\n";
echo regionOf(City::query()->whereNull('region')->where('name', 'Uden')->first()), "\n";
