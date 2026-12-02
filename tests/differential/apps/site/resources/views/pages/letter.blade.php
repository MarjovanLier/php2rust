<!DOCTYPE html>
<title>The first letter</title>
<p>[{{ $letter->read_at?->toW3cString() }}]</p>
<p>{{ $letter->created_at?->toW3cString() }} {{ $letter->updated_at?->toW3cString() }}</p>
