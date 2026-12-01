<?php

declare(strict_types=1);

use Illuminate\Support\Facades\Route;
use Spatie\ResponseCache\Middlewares\CacheResponse;

// The public pages, cached after their first answer.
Route::middleware(CacheResponse::class)->group(function (): void {
    Route::get('/', static fn() => view('pages.home'))->name('home');
    Route::get('/feed', static fn() => response('', 410));
    Route::permanentRedirect('/start', '/');
});

// A page that is never cached.
Route::get('/fresh', static fn() => view('pages.home'))->name('fresh');
