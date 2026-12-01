<x-layouts.site>
    <h1>Welcome</h1>
    <p>Notes on <a href="{{ route('about') }}">this site</a> &amp; its "pages".</p>
    @if (session('notice'))
        <p class="notice">{{ session('notice') }}</p>
    @endif
    <form method="post" action="{{ route('about') }}">
        @csrf
        <input name="name" value="{{ old('name') }}">
        @error('name')
            <p class="error">{{ $message }}</p>
        @enderror
        <select name="kind">
            <option value="a" {{ old('kind') === 'a' ? 'selected' : '' }}>A</option>
        </select>
    </form>
    @production
        <p>Live</p>
    @endproduction
</x-layouts.site>
