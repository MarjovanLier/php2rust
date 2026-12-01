<?php

declare(strict_types=1);

namespace App;

use Illuminate\Database\Eloquent\Model;

// A method that no file names is left out of the output: no converted code can run it, and
// Laravel calls no such method by name.
final class City extends Model
{
    protected $fillable = ['name'];

    public $timestamps = false;

    public function shout(): string
    {
        return strtoupper((string) $this->name);
    }

    public static function slugFor(string $name): string
    {
        return strtolower(str_replace(' ', '-', $name));
    }
}

$city = City::create(['name' => 'Sint Michielsgestel']);
echo $city->name, "\n";
