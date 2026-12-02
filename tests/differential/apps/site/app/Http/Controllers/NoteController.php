<?php

declare(strict_types=1);

namespace App\Http\Controllers;

use App\Models\Letter;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Log;
use Illuminate\Support\Facades\Validator;

/**
 * The note form: a visitor leaves a note for the studio.
 */
final class NoteController extends Controller
{
    private const CHECK_FAILED = 'We could not confirm that a person sent this note.';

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

        // The answer of a person check, which the string rule reads before string() does.
        $checkRules = Validator::make($request->only('check'), ['check' => ['required', 'string', 'max:64']]);
        if ($checkRules->fails() || $request->string('check')->toString() !== 'person') {
            Log::warning('Note check failed for {name}', [
                'name' => $request->string('name')->toString(),
                'code' => 7,
                'none' => null,
                'sent' => $request->filled('check'),
                'line' => "two\nlines / \u{e9}",
            ]);

            return redirect()->route('note')
                ->withInput()
                ->withErrors(['check' => self::CHECK_FAILED]);
        }

        Log::error('A note went through, {missing} stays');

        Letter::query()->create([
            'name' => $request->string('name')->toString(),
            'email' => $request->string('email')->toString(),
            'phone' => $request->filled('phone') ? $request->string('phone')->toString() : null,
            'body' => $request->string('note-text')->toString(),
            'mood' => $request->string('mood')->toString(),
        ]);

        return redirect()->route('note')->with('status', 'Thanks, your note is with us.');
    }
}
