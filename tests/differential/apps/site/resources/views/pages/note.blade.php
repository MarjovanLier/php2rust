<!DOCTYPE html>
<title>Leave a note</title>
@if (session('status'))
    <p role="status">{{ session('status') }}</p>
@endif
<form method="POST" action="{{ route('note.send') }}">
    @csrf
    <input name="name" value="{{ old('name') }}">
    <input name="homepage" value="">
    <textarea name="note-text">{{ old('note-text') }}</textarea>
    <button>Send</button>
</form>
