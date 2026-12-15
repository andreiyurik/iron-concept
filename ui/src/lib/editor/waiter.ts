export class Waiter {
  private waiting: (() => void)[] = [];

  constructor(private readonly withinMs: number) {}

  release(): void {
    for (const resume of this.waiting.splice(0)) resume();
  }

  until(ready: boolean): Promise<boolean> {
    if (ready) return Promise.resolve(true);
    return new Promise((resolve) => {
      const resume = () => {
        clearTimeout(timer);
        resolve(true);
      };
      const timer = setTimeout(() => {
        this.waiting = this.waiting.filter((w) => w !== resume);
        resolve(false);
      }, this.withinMs);
      this.waiting.push(resume);
    });
  }
}
