<!DOCTYPE html>
<html>
<head>
    <meta charset="utf-8">
    <title>A new note</title>
</head>
<body>
    <h1>A new note</h1>
    <p>Note {{ $letter->id }}, left on {{ $letter->created_at->format('j F Y \a\t H:i') }}</p>
    <p>From {{ $letter->name }} &lt;{{ $letter->email }}&gt;</p>
    @if($letter->phone)
        <p>Phone: {{ $letter->phone }}</p>
    @endif
    <p>Mood: {{ ucfirst($letter->mood) }}</p>
    <p>{{ $letter->body }}</p>
    <p><a href="{{ config('app.url') }}">Open the site</a></p>
</body>
</html>
