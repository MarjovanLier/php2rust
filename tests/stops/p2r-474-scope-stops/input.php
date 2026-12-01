<?php

declare(strict_types=1);

namespace App;

use Illuminate\Database\Eloquent\Builder;
use Illuminate\Database\Eloquent\Model;

// Each scope misses one condition of P2R-474, so P2R-401's stop holds.
final class City extends Model
{
    protected $fillable = ['name'];

    public $timestamps = false;

    /** An `or` link, which Laravel groups apart from the query's wheres. */
    public function scopeEither(Builder $query): Builder
    {
        return $query->whereNull('name')->orWhere('name', 'Uden');
    }

    /** A parameter beside the query. */
    public function scopeNamed(Builder $query, string $name): Builder
    {
        return $query->where('name', $name);
    }

    /** A value that is a call other than now(). */
    public function scopeLoud(Builder $query): Builder
    {
        return $query->where('name', strtoupper('uden'));
    }

    /** Not public. */
    protected function scopeHidden(Builder $query): Builder
    {
        return $query->whereNull('name');
    }

    /** Two statements. */
    public function scopeTwice(Builder $query): Builder
    {
        $query->whereNull('name');
        return $query;
    }

    /** No link. */
    public function scopeAll(Builder $query): Builder
    {
        return $query;
    }
}

// Each scope's name, so the input names it and P2R-401 does not leave it out.
echo 'either', "\n";
echo 'named', "\n";
echo 'loud', "\n";
echo 'hidden', "\n";
echo 'twice', "\n";
echo 'all', "\n";
