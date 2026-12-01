<?php

declare(strict_types=1);

namespace App\Models;

use Illuminate\Database\Eloquent\Model;
use Spatie\ResponseCache\Facades\ResponseCache;

/**
 * A notice whose writes empty the response cache, so a cached page shows it.
 */
final class Notice extends Model
{
    protected $fillable = ['text'];

    protected static function booted(): void
    {
        // clear() takes an array of tags, so it must not receive the model the event passes.
        // @mago-expect lint:prefer-first-class-callable
        static::saved(static fn() => ResponseCache::clear());
        // @mago-expect lint:prefer-first-class-callable
        static::deleted(static fn() => ResponseCache::clear());
    }
}
