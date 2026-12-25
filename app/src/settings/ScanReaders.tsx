import styles from "./ScanReaders.module.css";

/** How the two differ that a Mac has for reading scans. */
export function ScanReaders() {
  return (
    <>
      <table className={styles.readers}>
        <thead>
          <tr>
            <td />
            <th scope="col">Apple Vision</th>
            <th scope="col">PaddleOCR</th>
          </tr>
        </thead>
        <tbody>
          <tr>
            <th scope="row">Speed</th>
            <td>About 1 second a page</td>
            <td>1 to 4 seconds a page</td>
          </tr>
          <tr>
            <th scope="row">Languages</th>
            <td>The most common ones</td>
            <td>About 60, also Greek and Hindi</td>
          </tr>
          <tr>
            <th scope="row">Origin</th>
            <td>Part of macOS</td>
            <td>Open source, from Baidu</td>
          </tr>
        </tbody>
      </table>
      <p>Both work on your Mac. If one can’t read a language, the other does.</p>
    </>
  );
}
