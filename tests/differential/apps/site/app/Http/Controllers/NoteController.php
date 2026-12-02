<?php

declare(strict_types=1);

namespace App\Http\Controllers;

use App\Mail\NoteReceived;
use App\Models\Letter;
use Illuminate\Http\Client\ConnectionException;
use Illuminate\Http\RedirectResponse;
use Illuminate\Http\Request;
use Illuminate\Support\Facades\Http;
use Illuminate\Support\Facades\Log;
use Illuminate\Support\Facades\Mail;
use Illuminate\Support\Facades\Validator;
use SensitiveParameter;
use Throwable;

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

        $validated = $request->validate([
            'name' => ['required', 'string', 'min:2', 'max:40'],
            'email' => ['required', 'email', 'max:255'],
            'body' => ['required', 'string', 'min:5', 'max:500'],
            'mood' => ['required', 'in:glad,calm,busy'],
            'phone' => ['nullable', 'string', 'max:20'],
        ]);

        // The answer of a person check, which the string rule reads before string() does.
        $checkRules = Validator::make($request->only('check'), ['check' => ['required', 'string', 'max:64']]);
        if ($checkRules->fails() || ! $this->passesCheck($request->string('check')->toString(), $request->ip())) {
            Log::warning('Note check failed for {name}', [
                'name' => $request->string('name')->toString(),
                'code' => 7,
                'none' => null,
                'sent' => $request->filled('check'),
                'line' => "two\nlines / \u{e9}",
                'ip' => $request->ip(),
            ]);

            return redirect()->route('note')
                ->withInput()
                ->withErrors(['check' => self::CHECK_FAILED]);
        }

        Log::error('A note went through, {missing} stays');

        $letter = Letter::query()->create($validated);

        // Passing the note on must not fail the visitor's request.
        try {
            $studio = config()->string('services.check.studio', default: 'studio@example.test');
            Log::info('Note for {studio}', ['studio' => $studio]);
            Mail::to($studio)->send(new NoteReceived($letter));
            Log::info('Flag {flag}', ['flag' => config()->string('services.example.flag')]);
        } catch (Throwable $e) {
            Log::error('Note not passed on', ['letter' => $letter->id, 'error' => $e->getMessage()]);
        }

        return redirect()->route('note')->with('status', 'Thanks, your note is with us.');
    }

    /**
     * Asks the check service whether a person sent the note. When the service cannot be
     * reached or fails, the note is let through.
     */
    private function passesCheck(#[SensitiveParameter] string $answer, #[SensitiveParameter] ?string $ip): bool
    {
        try {
            $response = Http::asForm()
                ->connectTimeout(1)
                ->timeout(2)
                ->post((string) config('services.check.url'), [
                    'secret' => config()->string('services.check.secret'),
                    'response' => $answer,
                    'remoteip' => $ip,
                ]);
        } catch (ConnectionException $e) {
            Log::warning('Check service unreachable, note let through', ['error' => $e->getMessage()]);

            return true;
        }

        if ($response->serverError()) {
            Log::warning('Check service failed, note let through', ['status' => $response->status()]);

            return true;
        }

        return $response->json('success') === true;
    }
}
