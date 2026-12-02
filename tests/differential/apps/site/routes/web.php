<?php

declare(strict_types=1);

use App\Http\Controllers\NoteController;
use App\Http\Controllers\PageController;
use App\Http\Controllers\SitemapController;
use Illuminate\Support\Facades\Route;

// Old addresses of the journal, which moved.
Route::permanentRedirect('/blog', '/posts');
Route::permanentRedirect('/journal/', '/posts');
Route::permanentRedirect('/home', '/');

// Two statements of one path: the later replaces the earlier in its place.
Route::permanentRedirect('/archive', '/posts');
Route::permanentRedirect('/archive/', '/');

// Pages of the site, each a view in the site's layout.
Route::get('/', static fn() => view('pages.home'))->name('home');
Route::get('/about', static fn() => view('pages.about'))->name('about');

// Pages in the plain layout, which writes the page's structured data.
Route::get('/plain', static fn() => view('pages.plain'))->name('plain');
Route::get('/trail', static fn() => view('pages.trail'))->name('trail');

// Pages an editor writes, read through a controller.
Route::get('/hours', [PageController::class, 'hours'])->name('hours');
Route::get('/prices', [PageController::class, 'prices'])->name('prices');
Route::get('/noted', [PageController::class, 'noted'])->name('noted');
Route::get('/pages/{slug}', [PageController::class, 'show'])->name('pages.show');
Route::get('/written/{slug}', [PageController::class, 'written'])->name('pages.written');
// The written pages, one to a page of the list, and those of one tag.
Route::get('/diary', [PageController::class, 'index'])->name('diary');
Route::get('/tagged/{slug}', [PageController::class, 'tagged'])->name('tagged');
Route::get('/notes', [PageController::class, 'notes'])->name('notes');
// The note form, and the note it sends.
Route::get('/note', static fn() => view('pages.note'))->name('note');
Route::get('/letter', [PageController::class, 'letter'])->name('letter');
Route::post('/note', [NoteController::class, 'store'])->name('note.send');
Route::get('/sitemap.xml', [SitemapController::class, 'index'])->name('sitemap');
// Paths of a former platform that no longer exist.
Route::get('/{any}/feed', static fn() => response('', 410))->where('any', '.*');
Route::get('/feed', static fn() => response('', 410));
Route::get('/old-admin/{any?}', static fn() => response('', 410))->where('any', '.*');
Route::get('/legacy.php', static fn() => response('', 410));
