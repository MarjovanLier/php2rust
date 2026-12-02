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

        $request->validate([
            'name' => ['required', 'string', 'min:2', 'max:40'],
            'email' => ['required', 'email', 'max:255'],
            'note-text' => ['required', 'string', 'min:5', 'max:500'],
            'mood' => ['required', 'in:glad,calm,busy'],
            'phone' => ['nullable', 'string', 'max:20'],
        ]);

        return redirect()->route('note')->with('status', 'Thanks, your note is with us.');
    }
}
