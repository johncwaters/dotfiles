import fs from "node:fs";
import path from "node:path";

const MAX_MEMORY_FILE_BYTES = 1024 * 1024;

export function isRegularFileNotSymlink(filePath) {
  try {
    return fs.lstatSync(filePath).isFile();
  } catch {
    return false;
  }
}

export function realPathOrGiven(filePath) {
  try {
    return fs.realpathSync.native(filePath);
  } catch {
    return filePath;
  }
}

function contentOfBoundedRegularFile(fileDescriptor) {
  const fileStats = fs.fstatSync(fileDescriptor);
  if (!fileStats.isFile() || fileStats.size > MAX_MEMORY_FILE_BYTES) {
    return null;
  }
  const contentBuffer = Buffer.allocUnsafe(MAX_MEMORY_FILE_BYTES + 1);
  let totalBytesRead = 0;
  while (totalBytesRead < contentBuffer.length) {
    const bytesRead = fs.readSync(fileDescriptor, contentBuffer, totalBytesRead, contentBuffer.length - totalBytesRead, null);
    if (bytesRead === 0) {
      break;
    }
    totalBytesRead += bytesRead;
  }
  if (totalBytesRead > MAX_MEMORY_FILE_BYTES) {
    return null;
  }
  return contentBuffer.toString("utf8", 0, totalBytesRead);
}

export function readBoundedRegularFile(filePath, extraOpenFlags) {
  try {
    const fileDescriptor = fs.openSync(filePath, fs.constants.O_RDONLY | fs.constants.O_NONBLOCK | extraOpenFlags);
    try {
      return contentOfBoundedRegularFile(fileDescriptor);
    } finally {
      fs.closeSync(fileDescriptor);
    }
  } catch {
    return null;
  }
}

export function readWithoutFollowingSymlinks(filePath) {
  return readBoundedRegularFile(filePath, fs.constants.O_NOFOLLOW);
}

function isRepositoryRoot(directory) {
  const gitPath = path.join(directory, ".git");
  try {
    if (fs.statSync(gitPath).isFile()) return fs.readFileSync(gitPath, "utf8").startsWith("gitdir:");
    return fs.existsSync(path.join(gitPath, "HEAD"));
  } catch {
    return false;
  }
}

export function findRepositoryRoot(startDirectory) {
  let directory = startDirectory;
  while (!isRepositoryRoot(directory)) {
    const parentDirectory = path.dirname(directory);
    if (parentDirectory === directory) {
      return null;
    }
    directory = parentDirectory;
  }
  return directory;
}

export function directoriesFromRootTo(repositoryRoot, directory) {
  const directories = [];
  let current = directory;
  while (current.startsWith(repositoryRoot)) {
    directories.unshift(current);
    if (current === repositoryRoot) {
      return directories;
    }
    current = path.dirname(current);
  }
  return [];
}
