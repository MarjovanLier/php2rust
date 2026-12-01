<?php

declare(strict_types=1);

namespace App;

use Illuminate\Database\Eloquent\Model;

// Each method misses one condition of a finder, so P2R-401's stop holds.
final class City extends Model
{
    protected $fillable = ['name'];

    public $timestamps = false;

    // Two statements.
    public static function named(string $name): ?self
    {
        $query = self::query();
        return $query->where('name', $name)->first();
    }

    // Not nullable.
    public static function single(): self
    {
        return new self();
    }

    // Not public.
    protected static function hidden(string $name): ?self
    {
        return self::query()->where('name', $name)->first();
    }

    // Not static.
    public function sibling(string $name): ?self
    {
        return self::query()->where('name', $name)->first();
    }
}

// Each method's name, so the input names it and P2R-401 does not leave it out.
echo 'named', "\n";
echo 'single', "\n";
echo 'hidden', "\n";
echo 'sibling', "\n";
