<!DOCTYPE html>
<title>Leave a note</title>
@if (session('status'))
    <p role="status">{{ session('status') }}</p>
@endif
<form method="POST" action="{{ route('note.send') }}">
    @csrf
    <input name="name" value="{{ old('name') }}">
    @error('name')
        <p class="error">{{ $message }}</p>
    @enderror
    <input name="email" value="{{ old('email') }}">
    @error('email')
        <p class="error">{{ $message }}</p>
    @enderror
    <input name="homepage" value="">
    <textarea name="note-text">{{ old('note-text') }}</textarea>
    @error('note-text')
        <p class="error">{{ $message }}</p>
    @enderror
    <select name="mood">
        <option value="glad" {{ old('mood') === 'glad' ? 'selected' : '' }}>Glad</option>
        <option value="calm" {{ old('mood') === 'calm' ? 'selected' : '' }}>Calm</option>
    </select>
    @error('mood')
        <p class="error">{{ $message }}</p>
    @enderror
    <input name="phone" value="{{ old('phone') }}">
    @error('phone')
        <p class="error">{{ $message }}</p>
    @enderror
    <input name="check" value="{{ old('check') }}">
    @error('check')
        <p class="error">{{ $message }}</p>
    @enderror
    <button>Send</button>
</form>
