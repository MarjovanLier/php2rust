<?php

declare(strict_types=1);

namespace App;

use Illuminate\Database\Eloquent\Model;
use Spatie\ResponseCache\Facades\ResponseCache;

// The hooks keep the struct, but a write would run them, which the store does not.
final class Notice extends Model
{
    protected $fillable = ['slug'];

    public $timestamps = false;

    protected static function booted(): void
    {
        static::saved(static fn() => ResponseCache::clear());
    }
}

// A hook that is not a static closure, or a booted() that does more, keeps P2R-401's stop.
final class Banner extends Model
{
    protected $fillable = ['slug'];

    public $timestamps = false;

    protected static function booted(): void
    {
        static::saved(fn() => ResponseCache::clear());
    }
}

final class Ribbon extends Model
{
    protected $fillable = ['slug'];

    public $timestamps = false;

    protected static function booted(): void
    {
        static::saved(static fn() => ResponseCache::clear());
        echo 'booted';
    }
}

Notice::create(['slug' => 'opening']);
