import defaultMdxComponents from 'fumadocs-ui/mdx';
import { Steps, Step } from 'fumadocs-ui/components/steps';
import type { ComponentProps } from 'react';
import { Callout as DefaultCallout } from 'fumadocs-ui/components/callout';
import { Cards as DefaultCards } from 'fumadocs-ui/components/card';
import type { MDXComponents } from 'mdx/types';

type CalloutProps = ComponentProps<typeof DefaultCallout>;
type CardsProps = ComponentProps<typeof DefaultCards>;
import { Clip } from '@/components/clip';
import { SignalFlow } from '@/components/signal-flow';
import { Ui } from '@/components/ui';

function Callout({ className, ...props }: CalloutProps) {
  return (
    <DefaultCallout
      {...props}
      className={className ? `glass-callout ${className}` : 'glass-callout'}
    />
  );
}

function Cards({ className, ...props }: CardsProps) {
  return (
    <DefaultCards
      {...props}
      className={className ? `glass-cards ${className}` : 'glass-cards'}
    />
  );
}

export function getMDXComponents(components?: MDXComponents) {
  return {
    ...defaultMdxComponents,
    // The page shows its own title. An included file repeats it, so only its place stays.
    h1: ({ id }: ComponentProps<'h1'>) => <span id={id} />,
    Callout,
    Cards,
    Steps,
    Step,
    Clip,
    SignalFlow,
    Ui,
    ...components,
  } satisfies MDXComponents;
}


declare global {
  type MDXProvidedComponents = ReturnType<typeof getMDXComponents>;
}
