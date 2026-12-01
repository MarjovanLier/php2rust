<?php

declare(strict_types=1);

namespace App;

use Illuminate\Database\Eloquent\Model;
use Spatie\ResponseCache\Facades\ResponseCache;

// The hooks run only after a write, and only empty the response cache, so the model keeps
// its struct and the reads convert.
final class Notice extends Model
{
    protected $fillable = ['slug'];

    public $timestamps = false;

    protected static function booted(): void
    {
        static::saved(static fn() => ResponseCache::clear());
        static::deleted(static fn() => ResponseCache::clear());
    }
}

function slugOf(?Notice $notice): string
{
    return $notice === null ? 'none' : $notice->slug;
}

echo slugOf(Notice::find(1)), ' ', slugOf(Notice::query()->where('slug', 'opening')->first()), "\n";
