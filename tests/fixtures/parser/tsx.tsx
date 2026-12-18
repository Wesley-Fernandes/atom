interface Props {
  name: string;
  count?: number;
}

export function Hello({ name, count = 1 }: Props) {
  return (
    <section className="hello" data-count={count}>
      <h1>Hello, {name}!</h1>
      <>
        <span>count: {count}</span>
      </>
    </section>
  );
}

function countLabel(value: number): string {
  return `#${value}`;
}

export const badge = <strong>{countLabel(1)}</strong>;
