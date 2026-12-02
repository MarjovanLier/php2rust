<?php

declare(strict_types=1);

namespace App\Mail;

use App\Models\Letter;
use Illuminate\Bus\Queueable;
use Illuminate\Mail\Mailable;
use Illuminate\Mail\Mailables\Attachment;
use Illuminate\Mail\Mailables\Content;
use Illuminate\Mail\Mailables\Envelope;
use Illuminate\Queue\SerializesModels;

/**
 * The message the studio gets for each note a visitor leaves.
 */
final class NoteReceived extends Mailable
{
    use Queueable;
    use SerializesModels;

    public function __construct(
        public readonly Letter $letter,
    ) {}

    public function envelope(): Envelope
    {
        return new Envelope(
            replyTo: [$this->letter->email],
            subject: 'A new note from ' . $this->letter->name,
        );
    }

    public function content(): Content
    {
        return new Content(
            view: 'emails.note-received',
        );
    }

    /**
     * @return array<int, Attachment>
     */
    public function attachments(): array
    {
        return [];
    }
}
