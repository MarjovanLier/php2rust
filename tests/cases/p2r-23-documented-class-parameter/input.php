<?php

declare(strict_types=1);

// A parameter without a type whose docblock names one class takes that class: Mago checks
// every call against the docblock at error level.
final readonly class Post
{
    public function __construct(public string $title)
    {
    }
}

final readonly class Seo
{
    public function __construct(public string $title)
    {
    }

    /**
     * @param Post $post
     */
    public static function forPost($post): self
    {
        return new self($post->title . ' - Journal');
    }
}

/**
 * @param Post $post
 */
function titled($post): string
{
    return $post->title;
}

echo titled(new Post('a')), ' ', Seo::forPost(new Post('b'))->title, "\n";
