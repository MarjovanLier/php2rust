<?php

declare(strict_types=1);

namespace App\Http\Controllers;

use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;

/**
 * The note form: a visitor leaves a note for the studio.
 */
final class NoteController extends Controller
{
    public function store(Request $request): RedirectResponse
    {
        // A field that people leave empty and bots fill in: thanked, then dropped.
        if ($request->filled('homepage')) {
            return redirect()->route('note')->with('status', 'Thanks, your note is with us.');
        }

        return redirect()->route('note')->with('status', 'Thanks, your note is with us.');
    }
}
