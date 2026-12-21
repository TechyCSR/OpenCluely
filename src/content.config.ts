import { defineCollection, z } from 'astro:content';
import { glob } from 'astro/loaders';

const blog = defineCollection({
  loader: glob({ pattern: '**/*.{md,mdx}', base: './src/content/blog' }),
  schema: z.object({
    title: z.string(),
    description: z.string(),
    pubDate: z.coerce.date(),
    updatedDate: z.coerce.date().optional(),
    category: z.enum(['Engineering', 'Guides', 'Comparisons', 'Stealth', 'Releases']),
    tags: z.array(z.string()).default([]),
    coverImage: z.string().default('/og-image.png'),
    coverAlt: z.string().default('OpenCluely V2 desktop copilot preview'),
    quickAnswer: z.string(),
    readTime: z.string().default('5 min read'),
    featured: z.boolean().default(false),
    draft: z.boolean().default(false),
    faqs: z.array(z.object({ q: z.string(), a: z.string() })).default([]),
  }),
});

export const collections = { blog };
