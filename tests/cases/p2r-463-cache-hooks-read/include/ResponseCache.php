<?php

// A stand-in for spatie/laravel-responsecache's facade: the one method these tests name.

namespace Spatie\ResponseCache\Facades;

final class ResponseCache
{
    public static function clear(): bool
    {
        return true;
    }
}
